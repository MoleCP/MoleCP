//! AI Assistants → Sources → "Remote MCP servers" (ADR 0034): status, OAuth login on the user's click, fetching the tools, the tool
//! review and write access (both device settings). Tokens never leave Rust; the UI sees "logged in" only.

use molecp_catalog::remote::{Access, ToolState};
use molecp_data::TunnelInfo as _;
use molecp_data::remote::{self, Endpoint};
use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Emitter as _};

use super::{CmdResult, blocking};
use crate::core::AppCore;

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RemoteToolView {
    pub name: String,
    pub description: String,
    pub read_only_hint: Option<bool>,
    /// `new`, `changed`, `confirmed`.
    pub state: &'static str,
    /// The decision (confirmed / changed) or the suggestion (new): `read`, `write`, `excluded`.
    pub access: Access,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
#[allow(clippy::struct_excessive_bools)] // a view for the UI: independent flags
pub struct RemoteServerView {
    pub key: String,
    pub title: String,
    pub connection: String,
    pub url: String,
    /// The login runs in the browser (the server's own OAuth, OAuth code / OIDC / device code).
    pub oauth: bool,
    pub logged_in: bool,
    /// Server id of the tunnel ("" = direct).
    pub tunnel_server: String,
    /// `connected`, `connecting`, `disconnected`, `failed`, or "" when direct.
    pub tunnel_state: &'static str,
    pub write_access: bool,
    /// When the tools were fetched ("" = never).
    pub fetched: String,
    pub tools: Vec<RemoteToolView>,
    /// Tools that wait for the user's review (new or changed).
    pub pending: usize,
    /// Its waiting tools count for the sidebar badge and Sources → To Review (in use – `reviews::remote_counted`).
    pub counted: bool,
    /// The connection is not encrypted (http:// to another machine without a tunnel – ADR 0046); `None` = fine.
    pub warning: Option<String>,
}

fn find(core: &AppCore, key: &str) -> CmdResult<Endpoint> {
    remote::endpoint(&core.catalog(), key).ok_or_else(|| format!("Unknown MCP server “{key}” – reload the Connections"))
}

fn view(core: &AppCore, ep: &Endpoint) -> RemoteServerView {
    let settings = core.settings();
    let device = settings.mcp_remote.get(&ep.key);
    let cache = core.remote.cached_tools(ep);
    let tools: Vec<RemoteToolView> = remote::review_states(&cache, device)
        .into_iter()
        .map(|(tool, state)| {
            let (name, access) = match state {
                ToolState::New(a) => ("new", a),
                ToolState::Changed(a) => ("changed", a),
                ToolState::Confirmed(a) => ("confirmed", a),
            };
            RemoteToolView {
                name: tool.name,
                description: tool.description,
                read_only_hint: tool.read_only_hint,
                state: name,
                access,
            }
        })
        .collect();
    let (tunnel_server, tunnel_state) = ep.tunnel.as_ref().map_or((String::new(), ""), |(server, _, key)| {
        (server.clone(), core.access.tunnel_state(key).name())
    });
    RemoteServerView {
        key: ep.key.clone(),
        title: ep.title(),
        connection: ep.connection.clone(),
        url: ep.url.clone(),
        oauth: ep.login.auth.needs_browser(),
        logged_in: core.remote.logged_in(core.secrets.as_ref(), ep),
        tunnel_server,
        tunnel_state,
        write_access: device.is_some_and(|d| d.write_access),
        fetched: cache.fetched,
        pending: tools.iter().filter(|t| t.state != "confirmed").count(),
        counted: super::reviews::remote_counted(&settings, ep),
        tools,
        warning: molecp_core::connections::is_unencrypted_mcp_url(&ep.url, ep.tunnel.is_some())
            .then(|| format!("{} is {}", ep.url, molecp_core::connections::UNENCRYPTED_MCP_WARNING)),
    }
}

#[tauri::command]
pub async fn remote_mcp_list(app: AppHandle) -> CmdResult<Vec<RemoteServerView>> {
    blocking(app, |core, _| {
        Ok(remote::endpoints(&core.catalog())
            .iter()
            .map(|ep| view(core, ep))
            .collect())
    })
    .await
}

/// OAuth login: opens the system browser and waits for it (≤ 5 minutes) – only on the user's click. Fetches the tools
/// right after it: without them nothing can be reviewed and the Data tab cannot read tables (seen 2026-11-26 – the
/// login worked, but the list stayed empty until "Fetch Tools"). A failed fetch keeps the login; the review shows it.
#[tauri::command]
pub async fn remote_mcp_login(app: AppHandle, key: String) -> CmdResult<RemoteServerView> {
    blocking(app, move |core, _| {
        use tauri_plugin_opener::OpenerExt as _;
        let ep = find(core, &key)?;
        let open = |url: &str| -> Result<(), String> {
            core.app
                .opener()
                .open_url(url, None::<&str>)
                .map_err(|e| format!("Could not open the browser: {e}"))
        };
        let show = |code: &str, url: &str| {
            let _ = core.app.emit(
                "api-device-code",
                serde_json::json!({"key": ep.key, "userCode": code, "url": url}),
            );
            let _ = open(url);
        };
        core.remote
            .login(core.access.as_ref(), core.secrets.as_ref(), &ep, &open, &show)?;
        let _ = core
            .remote
            .refresh_tools(core.access.as_ref(), core.secrets.as_ref(), &ep);
        Ok(view(core, &ep))
    })
    .await
}

#[tauri::command]
pub async fn remote_mcp_logout(app: AppHandle, key: String) -> CmdResult<RemoteServerView> {
    blocking(app, move |core, _| {
        let ep = find(core, &key)?;
        core.remote.logout(core.secrets.as_ref(), &ep);
        Ok(view(core, &ep))
    })
    .await
}

/// Fetches `tools/list` (the tunnel must be connected – the user connects it in Connect).
#[tauri::command]
pub async fn remote_mcp_refresh(app: AppHandle, key: String) -> CmdResult<RemoteServerView> {
    blocking(app, move |core, _| {
        let ep = find(core, &key)?;
        core.remote
            .refresh_tools(core.access.as_ref(), core.secrets.as_ref(), &ep)
            .map_err(|e| e.text(&ep))?;
        Ok(view(core, &ep))
    })
    .await
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReviewInput {
    pub tool: String,
    pub access: Access,
}

/// The user's decisions for tools – bound to the tools' current fingerprints (a later change needs a new review).
#[tauri::command]
pub async fn remote_mcp_review(
    app: AppHandle,
    key: String,
    decisions: Vec<ReviewInput>,
) -> CmdResult<RemoteServerView> {
    blocking(app, move |core, _| {
        let ep = find(core, &key)?;
        let cache = core.remote.cached_tools(&ep);
        let chosen: Vec<_> = decisions
            .iter()
            .filter_map(|d| {
                cache
                    .tools
                    .iter()
                    .find(|t| t.name == d.tool)
                    .map(|t| (t.clone(), d.access))
            })
            .collect();
        if chosen.len() != decisions.len() {
            return Err("A tool has changed in the meantime – fetch the tools again".into());
        }
        core.update_settings(|s| {
            for (tool, access) in &chosen {
                remote::set_review(s, &ep.key, tool, *access);
            }
        });
        Ok(view(core, &ep))
    })
    .await
}

/// Write access for this device (the UI confirms with a warning first); every write call still asks.
#[tauri::command]
pub async fn remote_mcp_write_access(app: AppHandle, key: String, on: bool) -> CmdResult<RemoteServerView> {
    blocking(app, move |core, _| {
        let ep = find(core, &key)?;
        core.update_settings(|s| s.mcp_remote.entry(ep.key.clone()).or_default().write_access = on);
        Ok(view(core, &ep))
    })
    .await
}
