//! Connections → an API module or MCP server → Your settings → Login (ADR 0034 addendum 2026-12-15): the login values
//! of this device (key, token, password, client secret, AWS key, certificate passphrase – sent once to Rust, never
//! back; the UI sees "saved" only), the browser / device login, the certificate files and "Test Login". Everything
//! lives in the secret store / settings of this device: never in connections.yaml or an export.

use molecp_core::connections::HttpLogin;
use molecp_data::TunnelInfo as _;
use molecp_data::http_login::{self, LoginTest, SavedState};
use molecp_data::{api, remote};
use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Emitter as _};

use super::certificates::{self, CertOwner};
use super::{CmdResult, blocking};
use crate::core::AppCore;

/// Which module type the commands address.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum LoginModule {
    Api,
    Mcp,
}

/// One saved module with a login.
enum Target {
    Api(api::ApiEndpoint),
    Mcp(remote::Endpoint),
}

impl Target {
    fn find(core: &AppCore, kind: LoginModule, connection: &str, module: &str) -> CmdResult<Self> {
        let catalog = core.catalog();
        let found = match kind {
            LoginModule::Api => api::endpoints(&catalog)
                .into_iter()
                .find(|e| e.connection == connection && e.module.name == module)
                .map(Self::Api),
            LoginModule::Mcp => remote::endpoints(&catalog)
                .into_iter()
                .find(|e| e.connection == connection && e.module == module)
                .map(Self::Mcp),
        };
        found.ok_or_else(|| format!("Save the connection first – {connection} has no saved module “{module}”"))
    }

    fn key(&self) -> &str {
        match self {
            Self::Api(e) => &e.key,
            Self::Mcp(e) => &e.key,
        }
    }

    fn account(&self) -> String {
        match self {
            Self::Api(e) => e.secret_account(),
            Self::Mcp(e) => e.secret_account(),
        }
    }

    fn login(&self) -> &HttpLogin {
        match self {
            Self::Api(e) => &e.module.login,
            Self::Mcp(e) => &e.login,
        }
    }

    fn tunnel(&self) -> Option<&(String, usize, String)> {
        match self {
            Self::Api(e) => e.tunnel.as_ref(),
            Self::Mcp(e) => e.tunnel.as_ref(),
        }
    }

    /// Saved values changed: cached tokens (and the MCP session logged in with the old values) go.
    fn forget(&self, core: &AppCore) {
        match self {
            Self::Api(e) => core.apis.forget(e),
            Self::Mcp(e) => core.remote.forget(e),
        }
    }
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ModuleLoginView {
    /// The module's key (`<connection id>/<module>`) – matches `api-device-code` events.
    pub key: String,
    /// `HttpAuth::as_str`.
    pub auth: String,
    /// The login runs in the browser / with a device code.
    pub browser: bool,
    pub mtls: bool,
    /// The user name of the connection file ("" = each device saves its own – basic / digest / NTLM).
    pub user: String,
    /// Which values are saved (names only); `None` = the saved values stay locked.
    pub saved: Option<SavedState>,
    /// Everything the kind needs is saved; `None` = cannot tell (locked).
    pub ready: Option<bool>,
    /// Server id of the tunnel ("" = direct).
    pub tunnel_server: String,
    /// `connected`, `connecting`, `disconnected`, `failed`, or "" when direct.
    pub tunnel_state: &'static str,
}

fn view(core: &AppCore, t: &Target) -> ModuleLoginView {
    let login = t.login();
    let saved = http_login::state(core.secrets.as_ref(), &t.account());
    let (tunnel_server, tunnel_state) = t.tunnel().map_or((String::new(), ""), |(server, _, key)| {
        (server.clone(), core.access.tunnel_state(key).name())
    });
    ModuleLoginView {
        key: t.key().to_owned(),
        auth: login.auth.as_str().to_owned(),
        browser: login.auth.needs_browser(),
        mtls: login.client_cert,
        user: login.user.clone().unwrap_or_default(),
        ready: http_login::ready(login, saved),
        saved,
        tunnel_server,
        tunnel_state,
    }
}

/// The login state of a saved module (never prompts for the saved values).
#[tauri::command]
pub async fn module_login(
    app: AppHandle,
    kind: LoginModule,
    connection: String,
    module: String,
) -> CmdResult<ModuleLoginView> {
    blocking(app, move |core, _| {
        let t = Target::find(core, kind, &connection, &module)?;
        Ok(view(core, &t))
    })
    .await
}

/// Saves login values (key / token / password / client secret, AWS key id, certificate passphrase); empty = keep.
/// `clear` removes every saved value of the module, browser logins included.
#[tauri::command]
#[allow(clippy::too_many_arguments)] // one value per field of the form
pub async fn module_login_save(
    app: AppHandle,
    kind: LoginModule,
    connection: String,
    module: String,
    secret: Option<String>,
    id: Option<String>,
    cert_pass: Option<String>,
    clear: bool,
) -> CmdResult<ModuleLoginView> {
    blocking(app, move |core, _| {
        let t = Target::find(core, kind, &connection, &module)?;
        let owner = match kind {
            LoginModule::Api => CertOwner::Api,
            LoginModule::Mcp => CertOwner::Mcp,
        };
        if !clear {
            certificates::check_passphrase(core, owner, t.key(), cert_pass.as_deref())?;
        }
        http_login::save_values(
            core.secrets.as_ref(),
            &t.account(),
            secret.as_deref(),
            id.as_deref(),
            cert_pass.as_deref(),
            clear,
        )?;
        t.forget(core);
        Ok(view(core, &t))
    })
    .await
}

/// Browser (PKCE, the MCP server's own OAuth) or device-code login – only on the user's click. A device code is sent
/// as the event `api-device-code` (`{key, userCode, url}`) and the verification page opens in the browser.
#[tauri::command]
pub async fn module_login_browser(
    app: AppHandle,
    kind: LoginModule,
    connection: String,
    module: String,
) -> CmdResult<ModuleLoginView> {
    blocking(app, move |core, _| {
        use tauri_plugin_opener::OpenerExt as _;
        let t = Target::find(core, kind, &connection, &module)?;
        // "Cancel" (`module_login_cancel`) ends the wait for the browser / the device code
        let _waiting = molecp_data::login_wait::start(t.key());
        let open = |url: &str| -> Result<(), String> {
            core.app
                .opener()
                .open_url(url, None::<&str>)
                .map_err(|e| format!("Could not open the browser: {e}"))
        };
        let show = |code: &str, url: &str| {
            let _ = core.app.emit(
                "api-device-code",
                serde_json::json!({"key": t.key(), "userCode": code, "url": url}),
            );
            let _ = open(url);
        };
        match &t {
            Target::Api(e) => match e.module.login.auth {
                molecp_core::connections::HttpAuth::OauthDevice => {
                    core.apis.login_device(core.secrets.as_ref(), e, &show)?;
                }
                molecp_core::connections::HttpAuth::OauthCode | molecp_core::connections::HttpAuth::Oidc => {
                    core.apis.login_browser(core.secrets.as_ref(), e, &open)?;
                }
                _ => return Err("This API module has no browser login".into()),
            },
            Target::Mcp(e) => {
                core.remote
                    .login(core.access.as_ref(), core.secrets.as_ref(), e, &open, &show)?;
                // the review needs the tools (like AI Assistants → Sources → Remote Servers → Log in)
                let _ = core
                    .remote
                    .refresh_tools(core.access.as_ref(), core.secrets.as_ref(), e);
            }
        }
        Ok(view(core, &t))
    })
    .await
}

/// "Cancel" of a browser / device login that waits (`key` = the view's key): the login server may show an error and
/// never call back (“Invalid parameter: `redirect_uri`”). The running `module_login_browser` ends with "Login cancelled".
#[tauri::command]
pub fn module_login_cancel(key: String) -> bool {
    molecp_data::login_wait::cancel(&key)
}

/// "Test Login": one request with the saved login (API: `GET` of the description or the base URL; MCP: a fresh
/// session with `tools/list`). Through a tunnel the tunnel must be connected – the user connects it in Connect.
#[tauri::command]
pub async fn module_login_test(
    app: AppHandle,
    kind: LoginModule,
    connection: String,
    module: String,
) -> CmdResult<LoginTest> {
    blocking(app, move |core, _| {
        let t = Target::find(core, kind, &connection, &module)?;
        Ok(match &t {
            Target::Api(e) => core.apis.test_login(core.access.as_ref(), core.secrets.as_ref(), e),
            Target::Mcp(e) => core.remote.test_login(core.access.as_ref(), core.secrets.as_ref(), e),
        })
    })
    .await
}
