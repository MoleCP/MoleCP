//! The Certificate / Own CA rows of a login (ADR 0070) – Connections → an API / MCP module → Your settings → Login,
//! AI Assistants → Sources → APIs, and a Monitor check's login: choose a file, a Keychain identity (macOS) or a
//! certificate store entry (Windows), the own CA from a file or the Keychain, and "Keep a copy". The web view sees
//! public certificate details only – never a key, a passphrase or a file's content.

use molecp_data::client_cert::{self, CertView, StoreEntry};
use molecp_data::{api, remote};
use molecp_engine::settings::{CaChoice, ClientIdentity, TlsFiles};
use serde::{Deserialize, Serialize};
use tauri::AppHandle;

use super::{CmdResult, blocking, panels};
use crate::core::AppCore;

/// Whose login the rows belong to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum CertOwner {
    Api,
    Mcp,
    Monitor,
}

/// Which row a choice is for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum CertPart {
    Certificate,
    /// The key file of a PEM certificate without its key.
    Key,
    Ca,
}

/// Where the choice comes from; `none` removes it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum CertSource {
    File,
    Keychain,
    CertStore,
    None,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CertState {
    /// `keychain` (macOS), `certStore` (Windows) or none (files only).
    pub store: Option<&'static str>,
    /// A client certificate may come from a file (not on Windows – Schannel's curl can't use one).
    pub files: bool,
    pub certificate: Option<CertView>,
    pub ca: Option<CertView>,
}

/// The settings key and secret store account of the owner; an unknown module is refused.
struct Owner {
    kind: CertOwner,
    key: String,
    account: String,
}

impl Owner {
    fn find(core: &AppCore, kind: CertOwner, key: &str) -> CmdResult<Self> {
        let account = match kind {
            CertOwner::Api => api::endpoints(&core.catalog())
                .into_iter()
                .find(|e| e.key == key)
                .map(|e| e.secret_account()),
            CertOwner::Mcp => remote::endpoints(&core.catalog())
                .into_iter()
                .find(|e| e.key == key)
                .map(|e| e.secret_account()),
            CertOwner::Monitor => core
                .monitor
                .file()
                .is_ok_and(|f| f.checks.iter().any(|c| c.id == key))
                .then(|| molecp_core::monitor::secret_account(key)),
        };
        let account = account.ok_or_else(|| format!("Save it first – nothing saved under “{key}”"))?;
        Ok(Self {
            kind,
            key: key.to_owned(),
            account,
        })
    }

    fn tls(&self, core: &AppCore) -> TlsFiles {
        let s = core.settings();
        match self.kind {
            CertOwner::Api => s.api_modules.get(&self.key).map(|d| d.tls.clone()),
            CertOwner::Mcp => s.mcp_remote.get(&self.key).map(|d| d.tls.clone()),
            CertOwner::Monitor => s.monitor_checks.get(&self.key).map(|d| d.tls.clone()),
        }
        .unwrap_or_default()
    }

    fn update(&self, core: &AppCore, change: impl Fn(&mut TlsFiles)) {
        core.update_settings(|s| {
            let tls = match self.kind {
                CertOwner::Api => &mut s.api_modules.entry(self.key.clone()).or_default().tls,
                CertOwner::Mcp => &mut s.mcp_remote.entry(self.key.clone()).or_default().tls,
                CertOwner::Monitor => &mut s.monitor_checks.entry(self.key.clone()).or_default().tls,
            };
            change(tls);
        });
        // cached tokens / an MCP session logged in with the former certificate go
        match self.kind {
            CertOwner::Api => {
                if let Some(e) = api::endpoints(&core.catalog()).into_iter().find(|e| e.key == self.key) {
                    core.apis.forget(&e);
                }
            }
            CertOwner::Mcp => {
                if let Some(e) = remote::endpoints(&core.catalog())
                    .into_iter()
                    .find(|e| e.key == self.key)
                {
                    core.remote.forget(&e);
                }
            }
            CertOwner::Monitor => {}
        }
    }

    fn state(&self, core: &AppCore) -> CertState {
        let tls = self.tls(core);
        // the saved passphrase opens a PKCS#12 for its details – read without a prompt, never sent to the web view
        let pass = molecp_data::http_login::read(core.secrets.as_ref(), &self.account, false)
            .map(|s| s.cert_pass)
            .unwrap_or_default();
        CertState {
            store: client_cert::store_name(),
            files: client_cert::files_usable(),
            certificate: client_cert::describe_identity(core.secrets.as_ref(), &tls, Some(&pass)),
            ca: client_cert::describe_ca(&tls),
        }
    }
}

/// A fingerprint / thumbprint from the web view: hex only.
fn fingerprint(id: Option<String>) -> CmdResult<String> {
    let id = id.unwrap_or_default().to_ascii_lowercase();
    if id.is_empty() || id.len() > 64 || !id.chars().all(|c| c.is_ascii_hexdigit()) {
        return Err("Not a certificate fingerprint".into());
    }
    Ok(id)
}

fn pick(core: &AppCore, title: &str, extensions: &[&str]) -> CmdResult<Option<String>> {
    let Some(path) = panels::pick_file(core, title, None, Some(("Certificates", extensions))) else {
        return Ok(None);
    };
    let text = path.to_string_lossy().into_owned();
    if text.chars().any(char::is_control) {
        return Err("The file path contains control characters".into());
    }
    Ok(Some(text))
}

/// The Certificate / Own CA rows of a login.
#[tauri::command]
pub async fn cert_state(app: AppHandle, owner: CertOwner, key: String) -> CmdResult<CertState> {
    blocking(app, move |core, _| Ok(Owner::find(core, owner, &key)?.state(core))).await
}

/// Chooses (or with `none` removes) the certificate, its key file or the own CA. A file is checked when it is
/// chosen: something that is no certificate is refused right there.
#[tauri::command]
pub async fn cert_choose(
    app: AppHandle,
    owner: CertOwner,
    key: String,
    part: CertPart,
    source: CertSource,
    id: Option<String>,
) -> CmdResult<CertState> {
    blocking(app, move |core, _| {
        let o = Owner::find(core, owner, &key)?;
        let current = o.tls(core);
        match (part, source) {
            (CertPart::Certificate | CertPart::Key, CertSource::File) if !client_cert::files_usable() => {
                return Err(client_cert::WINDOWS_FILE.into());
            }
            (CertPart::Certificate, CertSource::File) => {
                let Some(path) = pick(core, "Client certificate", &["p12", "pfx", "pem", "crt", "cer"])? else {
                    return Ok(o.state(core));
                };
                let bytes = client_cert::read_file(std::path::Path::new(&path))?;
                molecp_api::client_cert::detect(&bytes).map_err(|e| e.to_string())?;
                o.update(core, |tls| {
                    tls.set_identity(ClientIdentity::File {
                        path: path.clone(),
                        key: None,
                    });
                });
            }
            (CertPart::Certificate, CertSource::Keychain) => {
                let sha256 = fingerprint(id)?;
                o.update(core, |tls| {
                    tls.set_identity(ClientIdentity::Keychain { sha256: sha256.clone() });
                });
            }
            (CertPart::Certificate, CertSource::CertStore) => {
                let sha1 = fingerprint(id)?;
                o.update(core, |tls| {
                    tls.set_identity(ClientIdentity::CertStore { sha1: sha1.clone() });
                });
            }
            (CertPart::Certificate, CertSource::None) => o.update(core, |tls| tls.set_identity(ClientIdentity::None)),
            (CertPart::Key, CertSource::File) => {
                let ClientIdentity::File { path, .. } = current.identity() else {
                    return Err("Choose the certificate file first".into());
                };
                let Some(key_path) = pick(core, "Client key", &["pem", "key"])? else {
                    return Ok(o.state(core));
                };
                let bytes = client_cert::read_file(std::path::Path::new(&key_path))?;
                molecp_api::client_cert::read_pem_key(&bytes).map_err(|e| e.to_string())?;
                o.update(core, |tls| {
                    tls.set_identity(ClientIdentity::File {
                        path: path.clone(),
                        key: Some(key_path.clone()),
                    });
                });
            }
            (CertPart::Key, CertSource::None) => {
                if let ClientIdentity::File { path, .. } = current.identity() {
                    o.update(core, |tls| {
                        tls.set_identity(ClientIdentity::File {
                            path: path.clone(),
                            key: None,
                        });
                    });
                }
            }
            (CertPart::Ca, CertSource::File) => {
                let Some(path) = pick(core, "CA certificate", &["pem", "crt", "cer"])? else {
                    return Ok(o.state(core));
                };
                let bytes = client_cert::read_file(std::path::Path::new(&path))?;
                molecp_api::client_cert::read_ca(&bytes).map_err(|e| e.to_string())?;
                o.update(core, |tls| tls.set_ca(CaChoice::File(path.clone())));
            }
            (CertPart::Ca, CertSource::Keychain) => {
                let sha256 = fingerprint(id)?;
                o.update(core, |tls| tls.set_ca(CaChoice::Keychain { sha256: sha256.clone() }));
            }
            (CertPart::Ca, CertSource::None) => o.update(core, |tls| tls.set_ca(CaChoice::System)),
            (CertPart::Key | CertPart::Ca, CertSource::CertStore) | (CertPart::Key, CertSource::Keychain) => {
                return Err("Not offered for this row".into());
            }
        }
        Ok(o.state(core))
    })
    .await
}

/// "Keep a copy" of the chosen Keychain certificate (off by default): on = export now – macOS asks – and seal it in
/// the saved values, so macOS asks once instead of every app run; off = remove the copy.
#[tauri::command]
pub async fn cert_keep_copy(app: AppHandle, owner: CertOwner, key: String, keep: bool) -> CmdResult<CertState> {
    blocking(app, move |core, _| {
        let o = Owner::find(core, owner, &key)?;
        let ClientIdentity::Keychain { sha256 } = o.tls(core).identity() else {
            return Err("Only a certificate from the Keychain can be kept as a copy".into());
        };
        client_cert::shared().keep_copy(core.secrets.as_ref(), &sha256, keep)?;
        Ok(o.state(core))
    })
    .await
}

/// The entries of the Keychain / certificate store picker (no prompt – certificates are public data).
#[tauri::command]
pub async fn cert_store_list(app: AppHandle, part: CertPart) -> CmdResult<Vec<StoreEntry>> {
    blocking(app, move |_, _| match part {
        CertPart::Ca => client_cert::store_cas(),
        CertPart::Certificate | CertPart::Key => client_cert::store_identities(),
    })
    .await
}

/// The passphrase check before a certificate passphrase is saved (rule 30): a PKCS#12 file must open with it.
pub fn check_passphrase(core: &AppCore, owner: CertOwner, key: &str, pass: Option<&str>) -> CmdResult<()> {
    let Some(pass) = pass.filter(|p| !p.is_empty()) else {
        return Ok(());
    };
    let o = Owner::find(core, owner, key)?;
    client_cert::check_passphrase(&o.tls(core), pass)
}
