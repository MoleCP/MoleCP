//! Keychain calls security-framework does not wrap (ADR 0070): exporting an identity as PKCS#12 for curl.

use core_foundation::base::TCFType as _;
use core_foundation::data::CFData;
use core_foundation::string::CFString;
use security_framework::identity::SecIdentity;
use security_framework_sys::import_export::{SecItemExport, SecItemImportExportKeyParameters, kSecFormatPKCS12};

/// `SecKeyImportExportParamsVersion` – the only version of the parameter struct.
const KEY_PARAMS_VERSION: u32 = 0;

/// The identity (certificate + private key) as PKCS#12 under `passphrase`. macOS asks the user whether MoleCP may
/// export the key; an `Err` carries the `OSStatus` (denied, cancelled, the key may not leave the Keychain).
pub fn export_pkcs12(identity: &SecIdentity, passphrase: &str) -> Result<Vec<u8>, i32> {
    let pass = CFString::new(passphrase);
    let params = SecItemImportExportKeyParameters {
        version: KEY_PARAMS_VERSION,
        flags: 0,
        passphrase: pass.as_CFTypeRef(),
        alertTitle: std::ptr::null(),
        alertPrompt: std::ptr::null(),
        accessRef: std::ptr::null_mut(),
        keyUsage: std::ptr::null(),
        keyAttributes: std::ptr::null(),
    };
    let mut data = std::ptr::null();
    // SAFETY: `identity` and `pass` are valid CF objects that outlive the call; `params` is a fully initialized
    // version-0 struct; `data` receives a +1 CFData on success, wrapped under the create rule below.
    let status = unsafe {
        SecItemExport(
            identity.as_CFTypeRef(),
            kSecFormatPKCS12,
            0,
            &raw const params,
            &raw mut data,
        )
    };
    if status != 0 {
        return Err(status);
    }
    if data.is_null() {
        return Err(-1);
    }
    // SAFETY: a successful export returns an owned CFData.
    let data = unsafe { CFData::wrap_under_create_rule(data) };
    Ok(data.bytes().to_vec())
}
