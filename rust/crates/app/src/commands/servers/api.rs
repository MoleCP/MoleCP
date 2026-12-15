//! AI Assistants → Sources → APIs (ADR 0060): the stored description (load from URL / upload / remove – only on the user's
//! click), the operation review (Read / Write / Excluded, team exclusions locked), write access, the login values
//! (sent once to Rust, never back – the UI sees "saved" only), the browser / device login and the client certificate
//! files of this device.

use molecp_api::rules::{Access, ExcludedBy};
use molecp_api::spec::Operation;
use molecp_core::connections::HttpAuth;
use molecp_data::TunnelInfo as _;
use molecp_data::api::{self, ApiEndpoint};
use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Emitter as _};

use super::{CmdResult, blocking, panels};
use crate::core::AppCore;

/// Largest description file accepted from the file dialog.
const MAX_FILE: u64 = molecp_api::yaml::MAX_BYTES as u64;

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ApiOperationView {
    pub id: String,
    pub method: String,
    pub path: String,
    pub summary: String,
    pub tags: Vec<String>,
    pub deprecated: bool,
    /// The decision (confirmed) or the proposal (pending): `read`, `write`, `excluded`.
    pub choice: Access,
    /// Never reviewed or changed since.
    pub pending: bool,
    /// A team rule decides (`excluded by the connections file`).
    pub locked: bool,
    /// Why it is excluded ("team rule DELETE /**", "your review", …) – `None` when the AI may use it.
    pub excluded: Option<String>,
    /// What the AI gets now: `read`, `write` or `None`.
    pub offered: Option<Access>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
#[allow(clippy::struct_excessive_bools)] // a view for the UI: independent flags
pub struct ApiModuleView {
    pub key: String,
    pub id: String,
    pub title: String,
    pub connection: String,
    pub base_url: String,
    /// `spec:` of the module ("" = not set).
    pub spec_source: String,
    pub spec_is_file: bool,
    pub auth: String,
    pub mtls: bool,
    pub ai: String,
    /// Server id of the tunnel ("" = direct).
    pub tunnel_server: String,
    /// `connected`, `connecting`, `disconnected`, `failed`, or "" when direct.
    pub tunnel_state: &'static str,
    pub write_access: bool,
    /// The stored description: where from, when, size, title + version ("" = not loaded).
    pub loaded_from: String,
    pub loaded: String,
    pub bytes: usize,
    pub sha256: String,
    pub spec_title: String,
    pub spec_version: String,
    pub spec_format: String,
    pub operations: Vec<ApiOperationView>,
    pub pending: usize,
    /// Team rules that match no operation (typo hint).
    pub unused_rules: Vec<String>,
    /// Login values saved (names only): `None` = locked / unreadable.
    pub secret_saved: Option<bool>,
    pub id_saved: Option<bool>,
    pub cert_pass_saved: Option<bool>,
    pub logged_in: Option<bool>,
    pub client_cert: String,
    pub client_key: String,
    pub ca_file: String,
    /// http to another machine without a tunnel.
    pub warning: Option<String>,
}

fn find(core: &AppCore, key: &str) -> CmdResult<ApiEndpoint> {
    api::endpoint(&core.catalog(), key).ok_or_else(|| format!("Unknown API module “{key}” – reload the Connections"))
}

fn op_view(op: &Operation, state: &molecp_api::rules::OpState, write_access: bool) -> ApiOperationView {
    ApiOperationView {
        id: op.id.clone(),
        method: op.method.as_str().to_owned(),
        path: op.path.clone(),
        summary: op.summary.clone(),
        tags: op.tags.clone(),
        deprecated: op.deprecated,
        choice: state.choice,
        pending: state.pending,
        locked: state.locked,
        excluded: state.excluded_by.as_ref().map(ExcludedBy::text),
        offered: molecp_api::rules::offered(state, write_access),
    }
}

fn view(core: &AppCore, ep: &ApiEndpoint) -> ApiModuleView {
    let settings = core.settings();
    let device = api::device(&settings, ep);
    let stored = core.apis.stored(ep);
    let (operations, unused) = stored.as_ref().map_or_else(
        || (Vec::new(), Vec::new()),
        |s| {
            let states = api::review_states(&s.spec, ep, &device);
            let ops: Vec<ApiOperationView> = s
                .spec
                .operations
                .iter()
                .zip(&states)
                .map(|(op, st)| op_view(op, st, device.write_access))
                .collect();
            let team = molecp_api::rules::TeamRules::parse(&ep.module.exclude, &ep.module.include).unwrap_or_default();
            let unused = team.unused(&s.spec.operations).into_iter().map(str::to_owned).collect();
            (ops, unused)
        },
    );
    let (tunnel_server, tunnel_state) = ep.tunnel.as_ref().map_or((String::new(), ""), |(server, _, key)| {
        (server.clone(), core.access.tunnel_state(key).name())
    });
    let login = molecp_data::http_login::state(core.secrets.as_ref(), &ep.secret_account());
    let m = &ep.module;
    ApiModuleView {
        key: ep.key.clone(),
        id: ep.id.clone(),
        title: ep.title(),
        connection: ep.connection.clone(),
        base_url: m.base_url.clone(),
        spec_source: m.spec.clone().unwrap_or_default(),
        spec_is_file: m.spec_is_file(),
        auth: m.login.auth.as_str().to_owned(),
        mtls: m.login.client_cert,
        ai: m.ai.as_str().to_owned(),
        tunnel_server,
        tunnel_state,
        write_access: device.write_access,
        loaded_from: stored.as_ref().map(|s| s.source.clone()).unwrap_or_default(),
        loaded: stored.as_ref().map(|s| s.loaded.clone()).unwrap_or_default(),
        bytes: stored.as_ref().map_or(0, |s| s.bytes),
        sha256: stored.as_ref().map(|s| s.sha256.clone()).unwrap_or_default(),
        spec_title: stored.as_ref().map(|s| s.spec.title.clone()).unwrap_or_default(),
        spec_version: stored.as_ref().map(|s| s.spec.version.clone()).unwrap_or_default(),
        spec_format: stored
            .as_ref()
            .map(|s| s.spec.format.title().to_owned())
            .unwrap_or_default(),
        pending: operations.iter().filter(|o| o.pending).count(),
        operations,
        unused_rules: unused,
        secret_saved: login.map(|l| l.secret),
        id_saved: login.map(|l| l.id),
        cert_pass_saved: login.map(|l| l.cert_pass),
        logged_in: login.map(|l| l.tokens),
        client_cert: device.tls.client_cert,
        client_key: device.tls.client_key,
        ca_file: device.tls.ca_file,
        warning: molecp_core::connections::is_unencrypted_mcp_url(&m.base_url, ep.tunnel.is_some()).then(|| {
            format!(
                "{} is {}",
                m.base_url,
                molecp_core::connections::UNENCRYPTED_MCP_WARNING
            )
        }),
    }
}

#[tauri::command]
pub async fn api_modules(app: AppHandle) -> CmdResult<Vec<ApiModuleView>> {
    blocking(app, |core, _| {
        Ok(api::endpoints(&core.catalog())
            .iter()
            .map(|ep| view(core, ep))
            .collect())
    })
    .await
}

/// AI Assistants → Data Catalog: one operation as AI assistants would see it (parameters, body and answer schemas) –
/// also for excluded operations (the user's documentation view; the assistant never gets those).
#[tauri::command]
pub async fn api_operation_text(app: AppHandle, key: String, operation: String) -> CmdResult<String> {
    blocking(app, move |core, _| {
        let ep = find(core, &key)?;
        let stored = core.apis.stored(&ep).ok_or("The description is not loaded")?;
        let op = stored.spec.operation(&operation).ok_or("Unknown operation")?;
        let device = api::device(&core.settings(), &ep);
        let states = api::review_states(&stored.spec, &ep, &device);
        let access = stored
            .spec
            .operations
            .iter()
            .zip(&states)
            .find(|(o, _)| o.id == op.id)
            .map_or(Access::Excluded, |(_, s)| s.choice);
        Ok(molecp_api::tools::describe_text(&ep.id, &stored.spec, op, access))
    })
    .await
}

/// "Load from URL" / "Refresh": the module's `spec` URL (through its tunnel, with its login).
#[tauri::command]
pub async fn api_load(app: AppHandle, key: String) -> CmdResult<ApiModuleView> {
    blocking(app, move |core, _| {
        let ep = find(core, &key)?;
        core.apis
            .load_from_url(core.access.as_ref(), core.secrets.as_ref(), &ep)?;
        Ok(view(core, &ep))
    })
    .await
}

/// "Upload File…": a JSON or YAML description from the file dialog. `None` = cancelled.
#[tauri::command]
pub async fn api_upload(app: AppHandle, key: String) -> CmdResult<Option<ApiModuleView>> {
    blocking(app, move |core, _| {
        let ep = find(core, &key)?;
        let Some(path) = panels::pick_file(
            core,
            "API description (OpenAPI / Swagger)",
            None,
            Some(("OpenAPI", &["json", "yaml", "yml"])),
        ) else {
            return Ok(None);
        };
        let name = path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        let size = std::fs::metadata(&path).map_err(|e| format!("{name}: {e}"))?.len();
        if size > MAX_FILE {
            return Err(format!("{name} is larger than {} MB", MAX_FILE / 1024 / 1024));
        }
        let text = std::fs::read_to_string(&path).map_err(|e| format!("{name}: {e}"))?;
        core.apis.store_text(&ep, &format!("file {name}"), &text)?;
        Ok(Some(view(core, &ep)))
    })
    .await
}

/// "Remove Description": the AI sees no operation until it is loaded again.
#[tauri::command]
pub async fn api_remove_spec(app: AppHandle, key: String) -> CmdResult<ApiModuleView> {
    blocking(app, move |core, _| {
        let ep = find(core, &key)?;
        core.apis.remove(&ep);
        Ok(view(core, &ep))
    })
    .await
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ApiReviewInput {
    pub operation: String,
    pub access: Access,
}

/// The user's decisions – bound to the operations' current fingerprints. Team-excluded operations cannot be changed.
#[tauri::command]
pub async fn api_review(app: AppHandle, key: String, decisions: Vec<ApiReviewInput>) -> CmdResult<ApiModuleView> {
    blocking(app, move |core, _| {
        let ep = find(core, &key)?;
        let stored = core.apis.stored(&ep).ok_or("The description is not loaded")?;
        let team = molecp_api::rules::TeamRules::parse(&ep.module.exclude, &ep.module.include).unwrap_or_default();
        let mut chosen = Vec::new();
        for d in &decisions {
            let op = stored
                .spec
                .operation(&d.operation)
                .ok_or("An operation has changed in the meantime – load the description again")?;
            if team.excludes(op).is_some() {
                return Err(format!("{} is excluded by the connections file", op.id));
            }
            chosen.push((op.clone(), d.access));
        }
        core.update_settings(|s| {
            for (op, access) in &chosen {
                api::set_review(s, &ep.key, op, *access);
            }
        });
        Ok(view(core, &ep))
    })
    .await
}

/// Write access for this device (the UI confirms with a warning first); every write call still asks.
#[tauri::command]
pub async fn api_write_access(app: AppHandle, key: String, on: bool) -> CmdResult<ApiModuleView> {
    blocking(app, move |core, _| {
        let ep = find(core, &key)?;
        core.update_settings(|s| s.api_modules.entry(ep.key.clone()).or_default().write_access = on);
        Ok(view(core, &ep))
    })
    .await
}

/// Saves login values (key / token / password / client secret, AWS key id, certificate passphrase); empty = keep.
/// `clear` removes every saved value of the module, browser logins included.
#[tauri::command]
pub async fn api_save_login(
    app: AppHandle,
    key: String,
    secret: Option<String>,
    id: Option<String>,
    cert_pass: Option<String>,
    clear: bool,
) -> CmdResult<ApiModuleView> {
    blocking(app, move |core, _| {
        let ep = find(core, &key)?;
        molecp_data::http_login::save_values(
            core.secrets.as_ref(),
            &ep.secret_account(),
            secret.as_deref(),
            id.as_deref(),
            cert_pass.as_deref(),
            clear,
        )?;
        core.apis.forget(&ep);
        Ok(view(core, &ep))
    })
    .await
}

/// Browser (PKCE) or device-code login – only on the user's click. The device code is sent to the UI as the event
/// `api-device-code` (`{key, userCode, url}`) and the verification page opens in the browser.
#[tauri::command]
pub async fn api_login(app: AppHandle, key: String) -> CmdResult<ApiModuleView> {
    blocking(app, move |core, _| {
        use tauri_plugin_opener::OpenerExt as _;
        let ep = find(core, &key)?;
        let open = |url: &str| -> Result<(), String> {
            core.app
                .opener()
                .open_url(url, None::<&str>)
                .map_err(|e| format!("Could not open the browser: {e}"))
        };
        match ep.module.login.auth {
            HttpAuth::OauthDevice => {
                let show = |code: &str, url: &str| {
                    let _ = core.app.emit(
                        "api-device-code",
                        serde_json::json!({"key": ep.key, "userCode": code, "url": url}),
                    );
                    let _ = open(url);
                };
                core.apis.login_device(core.secrets.as_ref(), &ep, &show)?;
            }
            HttpAuth::OauthCode | HttpAuth::Oidc => core.apis.login_browser(core.secrets.as_ref(), &ep, &open)?,
            _ => return Err("This API module has no browser login".into()),
        }
        Ok(view(core, &ep))
    })
    .await
}

/// Which file of the device settings `api_pick_file` sets.
#[derive(Debug, Clone, Copy, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ApiFile {
    ClientCert,
    ClientKey,
    CaFile,
}

/// Chooses (or with `clear` removes) a certificate / key / CA file of this device. Only the path is stored.
#[tauri::command]
pub async fn api_pick_file(app: AppHandle, key: String, file: ApiFile, clear: bool) -> CmdResult<ApiModuleView> {
    blocking(app, move |core, _| {
        let ep = find(core, &key)?;
        let path = if clear {
            String::new()
        } else {
            let title = match file {
                ApiFile::ClientCert => "Client certificate (PEM)",
                ApiFile::ClientKey => "Client key (PEM)",
                ApiFile::CaFile => "CA certificate (PEM)",
            };
            let Some(path) = panels::pick_file(core, title, None, None) else {
                return Ok(view(core, &ep));
            };
            let text = path.to_string_lossy().into_owned();
            if text.chars().any(char::is_control) {
                return Err("The file path contains control characters".into());
            }
            text
        };
        core.update_settings(|s| {
            let d = s.api_modules.entry(ep.key.clone()).or_default();
            match file {
                ApiFile::ClientCert => d.tls.client_cert.clone_from(&path),
                ApiFile::ClientKey => d.tls.client_key.clone_from(&path),
                ApiFile::CaFile => d.tls.ca_file.clone_from(&path),
            }
        });
        Ok(view(core, &ep))
    })
    .await
}
