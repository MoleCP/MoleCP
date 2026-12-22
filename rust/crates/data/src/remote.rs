//! Remote MCP servers through the gateway (ADR 0034): `mcp` modules of the connections, HTTP over the system `curl`
//! (request incl. bearer token on stdin – never in argv), streamable-HTTP sessions, OAuth 2.1 login on the user's
//! click (loopback listener on 127.0.0.1), the tool cache and the device review. Tokens live only in the secret store.

use std::collections::HashMap;
use std::io::{Read as _, Write as _};
use std::net::TcpListener;
use std::path::PathBuf;
use std::process::Stdio;
use std::sync::Mutex;
use std::sync::atomic::{AtomicI64, Ordering};
use std::time::{Duration, Instant};

use molecp_catalog::remote::{self as pure, Access, AuthServer, HttpResponse, RemoteTool, Reviewed, Tokens, ToolState};
use molecp_core::connections::{HttpAuth, HttpLogin, ModuleKind, url_host_port};
use molecp_core::models::ForwardKind;
use molecp_engine::servers::Catalog;
use molecp_engine::settings::{RemoteMcpSettings, Settings, ToolReview};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::access::{SecretAccess, TunnelInfo, TunnelStatus};
use crate::http_login::{self, LoginError, LoginTest, Logins, Parts, TestOutcome};

fn locked<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// Largest response body accepted from a remote MCP server.
const MAX_RESPONSE: usize = 8 * 1024 * 1024;
/// Time limit of one HTTP request.
const REQUEST_SECONDS: u64 = 120;
/// How long the browser login may take.
const LOGIN_SECONDS: u64 = 300;

/// One `mcp` module of a connection.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Endpoint {
    /// `<connection id>/<module name>` – key of settings, secret store account and tool cache.
    pub key: String,
    /// Connection name (shown, gateway tool prefix).
    pub connection: String,
    pub module: String,
    pub url: String,
    /// How the server logs in (ADR 0034 addendum 2026-12-15: every kind of an API module, plus the server's own
    /// `oauth`).
    pub login: HttpLogin,
    /// Through a tunnel of the connection: server id, forward index and the module's own tunnel key (ADR 0033).
    pub tunnel: Option<(String, usize, String)>,
}

impl Endpoint {
    pub fn title(&self) -> String {
        format!("{} · {}", self.connection, self.module)
    }

    /// The secret store entry of the login values / tokens.
    pub fn secret_account(&self) -> String {
        format!("mcp {}", self.key)
    }
}

/// Every `mcp` module of the loaded connections.
pub fn endpoints(catalog: &Catalog) -> Vec<Endpoint> {
    let mut list = Vec::new();
    for c in &catalog.file.connections {
        for m in &c.modules {
            let ModuleKind::Mcp(mcp) = &m.kind else { continue };
            let tunnel = mcp.local_port.and_then(|_| {
                let server = catalog.server(c.name())?;
                let index = server
                    .forwards
                    .iter()
                    .position(|f| f.kind == ForwardKind::Mcp && f.name.as_deref() == Some(mcp.name.as_str()))?;
                Some((server.id.clone(), index, server.tunnel_key(index)?))
            });
            list.push(Endpoint {
                key: format!("{}/{}", c.id, mcp.name),
                connection: c.name().to_owned(),
                module: mcp.name.clone(),
                url: mcp.url.clone(),
                login: mcp.login.clone(),
                tunnel,
            });
        }
    }
    list
}

pub fn endpoint(catalog: &Catalog, key: &str) -> Option<Endpoint> {
    endpoints(catalog).into_iter().find(|e| e.key == key)
}

/// Why a remote request failed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RemoteError {
    /// OAuth: no (valid) login – "Log in" in AI Assistants → Sources.
    NeedsLogin,
    /// OAuth: a saved login may exist, but the saved passwords stay locked (unlock prompt cancelled) or the secret
    /// store could not be read – never reported as "not logged in" (that sent the user to a needless new login after
    /// an app restart, 2026-11-26).
    LoginLocked,
    /// The tunnel of the connection is not connected.
    TunnelDown,
    /// The HTTP request did not get through (curl error: refused, timeout, DNS). Only inside `Remote` – `request`
    /// reports it as `Failed` after ending the session.
    Unreachable(String),
    Failed(String),
}

impl From<LoginError> for RemoteError {
    fn from(e: LoginError) -> Self {
        match e {
            LoginError::NeedsLogin => Self::NeedsLogin,
            LoginError::Locked => Self::LoginLocked,
            LoginError::Failed(text) => Self::Failed(text),
        }
    }
}

impl RemoteError {
    pub fn text(&self, ep: &Endpoint) -> String {
        match self {
            Self::NeedsLogin if ep.login.auth.needs_browser() => format!(
                "{}: not logged in – click “Log in” in MoleCP (Connections → the MCP module, or AI Assistants → \
                 Sources → Remote Servers)",
                ep.title()
            ),
            Self::NeedsLogin => format!(
                "{}: the login was refused or is not saved – ask the user to enter it in MoleCP (Connections → the \
                 MCP module → Your settings)",
                ep.title()
            ),
            Self::LoginLocked => format!(
                "{}: the saved login could not be read – the saved passwords in MoleCP stay locked (unlock prompt \
                 cancelled) or the keychain access was denied; ask the user to confirm the prompt, then try again",
                ep.title()
            ),
            Self::TunnelDown => format!("{}: the tunnel of {} is not connected", ep.title(), ep.connection),
            Self::Failed(text) | Self::Unreachable(text) => format!("{}: {text}", ep.title()),
        }
    }
}

// MARK: HTTP over curl

/// One HTTP request.
#[derive(Debug, Clone, Default)]
pub struct Request {
    pub method: &'static str,
    pub url: String,
    pub headers: Vec<(String, String)>,
    pub body: Option<String>,
    /// `host:port:127.0.0.1:<local port>` – HTTPS through a tunnel keeps host name and TLS name.
    pub connect_to: Option<String>,
    /// Further curl options of the login (API modules, ADR 0060): name from a fixed set chosen by the app, value
    /// quoted like every other value (`user`, `digest`, `aws-sigv4`, `cert`, `cacert`, …).
    pub options: Vec<(&'static str, Option<String>)>,
    /// Files the options name (a client certificate written for this call, ADR 0070): alive until curl ended.
    pub files: Vec<std::sync::Arc<molecp_platform::memfile::MemFile>>,
}

/// A value inside a curl config file: double quotes with backslash escapes.
pub(crate) fn config_value(value: &str) -> String {
    let mut out = String::with_capacity(value.len() + 2);
    out.push('"');
    for c in value.chars() {
        match c {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if c.is_control() => {}
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

/// The curl config of a request (sent on stdin).
pub fn curl_config(request: &Request) -> String {
    let mut lines = vec![
        format!("url = {}", config_value(&request.url)),
        format!("request = {}", config_value(request.method)),
        // only http(s), no redirects to anything else
        "proto = \"=http,https\"".to_owned(),
        // no proxy from the environment (`http(s)_proxy`, `ALL_PROXY`) sees the token or the tunnel's 127.0.0.1
        "noproxy = \"*\"".to_owned(),
        format!("max-time = {REQUEST_SECONDS}"),
        "connect-timeout = 15".to_owned(),
    ];
    for (name, value) in &request.headers {
        lines.push(format!("header = {}", config_value(&format!("{name}: {value}"))));
    }
    if let Some(body) = &request.body {
        lines.push(format!("data-binary = {}", config_value(body)));
    }
    if let Some(connect_to) = &request.connect_to {
        lines.push(format!("connect-to = {}", config_value(connect_to)));
    }
    for (name, value) in &request.options {
        lines.push(match value {
            Some(v) => format!("{name} = {}", config_value(v)),
            None => (*name).to_owned(),
        });
    }
    lines.join("\n") + "\n"
}

/// Runs curl: `-q` first (no `~/.curlrc`), `-sS`, headers to stdout (`-D -`), the request from stdin (`-K -`).
pub fn send(curl: &std::path::Path, request: &Request) -> Result<HttpResponse, String> {
    send_with(curl, request, false)
}

/// `tls12`: the second try of `client_cert::retry_with_tls12` (Apple's `LibreSSL` curl and an `OpenSSL` 4 server).
fn send_with(curl: &std::path::Path, request: &Request, tls12: bool) -> Result<HttpResponse, String> {
    let mut config = curl_config(request);
    if tls12 {
        config.push_str("tls-max = \"1.2\"\n");
    }
    let mut child = molecp_platform::command::command(curl)
        .args(["-q", "-sS", "--http1.1", "-D", "-", "-K", "-"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("curl could not be started: {e}"))?;
    if let Some(mut stdin) = child.stdin.take() {
        stdin.write_all(config.as_bytes()).map_err(|e| format!("curl: {e}"))?;
    }
    let mut stdout = Vec::new();
    let mut stderr = String::new();
    if let Some(out) = child.stdout.take() {
        out.take(MAX_RESPONSE as u64 + 64 * 1024)
            .read_to_end(&mut stdout)
            .map_err(|e| format!("curl: {e}"))?;
    }
    if let Some(mut err) = child.stderr.take() {
        let _ = err.read_to_string(&mut stderr);
    }
    let status = child.wait().map_err(|e| format!("curl: {e}"))?;
    if !status.success() {
        let text = stderr.trim();
        if !tls12 && molecp_api::client_cert::retry_with_tls12(text) {
            return send_with(curl, request, true);
        }
        return Err(if text.is_empty() {
            format!("curl failed ({status})")
        } else if let Some(hint) = molecp_api::client_cert::explain_tls_error(text) {
            // a client certificate / CA problem names the next step (ADR 0070); curl's words stay for the log
            format!("{hint} ({})", text.trim_start_matches("curl: "))
        } else {
            text.trim_start_matches("curl: ").to_owned()
        });
    }
    if stdout.len() > MAX_RESPONSE {
        return Err("The answer is too large".into());
    }
    pure::parse_http(&String::from_utf8_lossy(&stdout)).ok_or_else(|| "No HTTP answer".to_owned())
}

// MARK: gateway state

/// Tools of one endpoint as fetched last time (`catalog/mcp-<connection>@<module>.json`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct ToolCache {
    pub fetched: String,
    pub tools: Vec<RemoteTool>,
}

/// What a "Connect" of the Data tab is doing for a server (ADR 0036 addendum 2026-11-27), next to the session.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Progress {
    /// Progress text ("Connecting to the MCP server…", "Log in in your browser…").
    Connecting(String),
    /// Why the last Connect failed (shown until the next Connect / Disconnect).
    Failed(String),
}

/// Called when a session opened or ended or a Connect made progress – the app relays the Data tab state from it.
/// It only signals (sends on a channel): it runs while a request is going on.
type ChangeHook = Box<dyn Fn() + Send + Sync>;

/// Sessions, request ids and the tool caches of the remote MCP servers.
pub struct Remote {
    cache_dir: PathBuf,
    /// Open streamable-HTTP sessions (`Mcp-Session-Id`, "" for servers without sessions). An open session is what
    /// the Data tab shows as "connected" – a server is never connected just because it is reachable (2026-11-27).
    sessions: Mutex<HashMap<String, String>>,
    progress: Mutex<HashMap<String, Progress>>,
    on_change: Mutex<Option<ChangeHook>>,
    next_id: AtomicI64,
    version: String,
    /// Logins of every kind but the server's own OAuth (client credentials tokens in memory).
    logins: Logins,
}

impl std::fmt::Debug for Remote {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Remote")
            .field("cache_dir", &self.cache_dir)
            .field("sessions", &locked(&self.sessions).len())
            .finish_non_exhaustive()
    }
}

/// One remote tool for the gateway (offered to AI assistants).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Offered {
    pub endpoint: Endpoint,
    pub tool: RemoteTool,
    pub access: Access,
    pub gateway_name: String,
}

impl Remote {
    pub fn new(cache_dir: PathBuf, version: &str) -> Self {
        Self {
            cache_dir,
            sessions: Mutex::new(HashMap::new()),
            progress: Mutex::new(HashMap::new()),
            on_change: Mutex::new(None),
            next_id: AtomicI64::new(10),
            version: version.to_owned(),
            logins: Logins::default(),
        }
    }

    pub fn set_on_change(&self, hook: ChangeHook) {
        *locked(&self.on_change) = Some(hook);
    }

    fn changed(&self) {
        if let Some(hook) = locked(&self.on_change).as_ref() {
            hook();
        }
    }

    fn open_session(&self, ep: &Endpoint, id: String) {
        locked(&self.sessions).insert(ep.key.clone(), id);
        self.changed();
    }

    fn end_session(&self, ep: &Endpoint) {
        let ended = locked(&self.sessions).remove(&ep.key).is_some();
        if ended {
            self.changed();
        }
    }

    /// A session with the server is open (the Data tab's "connected").
    pub fn session_open(&self, ep: &Endpoint) -> bool {
        locked(&self.sessions).contains_key(&ep.key)
    }

    pub fn progress(&self, ep: &Endpoint) -> Option<Progress> {
        locked(&self.progress).get(&ep.key).cloned()
    }

    pub fn set_progress(&self, ep: &Endpoint, progress: Option<Progress>) {
        {
            let mut all = locked(&self.progress);
            match progress {
                Some(p) => all.insert(ep.key.clone(), p),
                None => all.remove(&ep.key),
            };
        }
        self.changed();
    }

    /// The user's "Disconnect": forgets the session (the next request – also of an AI assistant – opens a new one).
    pub fn disconnect(&self, ep: &Endpoint) {
        locked(&self.progress).remove(&ep.key);
        locked(&self.sessions).remove(&ep.key);
        self.changed();
    }

    fn cache_path(&self, ep: &Endpoint) -> PathBuf {
        let name: String = ep
            .key
            .chars()
            .map(|c| {
                if c.is_ascii_alphanumeric() || c == '-' || c == '_' || c == '.' {
                    c
                } else {
                    '@'
                }
            })
            .collect();
        self.cache_dir.join(format!("mcp-{name}.json"))
    }

    /// The stored tool list's file – its time and size tell the sidebar's review count when to count again.
    pub fn cache_file(&self, ep: &Endpoint) -> PathBuf {
        self.cache_path(ep)
    }

    pub fn cached_tools(&self, ep: &Endpoint) -> ToolCache {
        std::fs::read_to_string(self.cache_path(ep))
            .ok()
            .and_then(|t| serde_json::from_str(&t).ok())
            .unwrap_or_default()
    }

    fn save_tools(&self, ep: &Endpoint, cache: &ToolCache) {
        if molecp_platform::fs::create_private_dir(&self.cache_dir).is_ok()
            && let Ok(text) = serde_json::to_string_pretty(cache)
        {
            let _ = molecp_platform::fs::write_private(&self.cache_path(ep), text.as_bytes());
        }
    }

    /// The tools AI assistants may use: reviewed, unchanged, read – or write while write access is on.
    pub fn offered(&self, catalog: &Catalog, settings: &Settings) -> Vec<Offered> {
        let mut list = Vec::new();
        // a module switched off on this device offers no tools (ADR 0053)
        for ep in endpoints(catalog)
            .into_iter()
            .filter(|e| !settings.module_off(&e.connection, &e.module))
        {
            let device = settings.mcp_remote.get(&ep.key);
            for tool in self.cached_tools(&ep).tools {
                let state = ToolState::of(&tool, review_of(device, &tool.name).as_ref());
                if let Some(access) = state.offered(device.is_some_and(|d| d.write_access)) {
                    list.push(Offered {
                        gateway_name: pure::gateway_name(&ep.connection, &ep.module, &tool.name),
                        endpoint: ep.clone(),
                        tool,
                        access,
                    });
                }
            }
        }
        list
    }

    /// Remote MCP servers whose tools an assistant cannot use (all) yet, one line each for `find_tools` – "not found"
    /// is otherwise all an assistant can say about a server that only lacks the review. Excluded tools are not
    /// mentioned (ADR 0060).
    pub fn waiting(&self, catalog: &Catalog, settings: &Settings) -> Vec<String> {
        endpoints(catalog)
            .into_iter()
            .filter(|e| !settings.module_off(&e.connection, &e.module))
            .filter_map(|ep| {
                let device = settings.mcp_remote.get(&ep.key);
                let states = review_states(&self.cached_tools(&ep), device);
                let pending = states
                    .iter()
                    .filter(|(_, s)| matches!(s, ToolState::New(_) | ToolState::Changed(_)))
                    .count();
                let writing = states
                    .iter()
                    .filter(|(_, s)| *s == ToolState::Confirmed(Access::Write))
                    .count();
                let title = ep.title();
                if states.is_empty() {
                    Some(format!(
                        "{title}: its tools were not fetched yet (log in if needed, then fetch and confirm them)"
                    ))
                } else if pending > 0 {
                    Some(format!("{title}: {pending} tool(s) wait for the user's review"))
                } else if writing > 0 && !device.is_some_and(|d| d.write_access) {
                    Some(format!(
                        "{title}: {writing} writing tool(s), write access is switched off"
                    ))
                } else {
                    None
                }
            })
            .collect()
    }

    /// URL to call and curl's `connect-to` – through the tunnel: http URLs go to 127.0.0.1:<port> directly (the
    /// server builds its OAuth URLs from the Host header, so the browser can reach them too), https keeps the host
    /// name for TLS and only connects to the local port.
    fn target(app: &dyn TunnelInfo, ep: &Endpoint) -> Result<(String, Option<String>), RemoteError> {
        let Some((server, index, key)) = &ep.tunnel else {
            return Ok((ep.url.clone(), None));
        };
        if app.tunnel_state(key) != TunnelStatus::Connected {
            return Err(RemoteError::TunnelDown);
        }
        let port = app.forward_port(server, *index).ok_or(RemoteError::TunnelDown)?;
        let host_port = url_host_port(&ep.url).ok_or_else(|| RemoteError::Failed("invalid URL".into()))?;
        if ep.url.to_ascii_lowercase().starts_with("http://") {
            let rest = &ep.url["http://".len()..];
            let path = rest.find('/').map_or("", |i| &rest[i..]);
            return Ok((format!("http://127.0.0.1:{port}{path}"), None));
        }
        Ok((ep.url.clone(), Some(format!("{host_port}:127.0.0.1:{port}"))))
    }

    /// The saved tokens of the server's own OAuth: `Ok(None)` = not logged in, `Err(LoginLocked)` = maybe saved, but
    /// not readable now.
    fn tokens(secrets: &dyn SecretAccess, ep: &Endpoint, interactive: bool) -> Result<Option<Tokens>, RemoteError> {
        Ok(http_login::read(secrets, &ep.secret_account(), interactive)?.tokens)
    }

    /// Keeps the other saved values (a client key's passphrase) next to the tokens.
    fn save_tokens(secrets: &dyn SecretAccess, ep: &Endpoint, tokens: &Tokens) {
        let mut saved = http_login::read(secrets, &ep.secret_account(), true).unwrap_or_default();
        saved.tokens = Some(tokens.clone());
        http_login::save(secrets, &ep.secret_account(), &saved);
    }

    /// Everything the login needs is saved (never prompts: a locked store counts as not logged in).
    pub fn logged_in(&self, secrets: &dyn SecretAccess, ep: &Endpoint) -> bool {
        http_login::ready(&ep.login, http_login::state(secrets, &ep.secret_account())).unwrap_or(false)
    }

    /// Removes every saved value of the server (tokens, keys, passwords) and ends its session.
    pub fn logout(&self, secrets: &dyn SecretAccess, ep: &Endpoint) {
        secrets.delete(&ep.secret_account());
        self.forget(ep);
    }

    /// The saved values changed: cached client tokens and the session (logged in with the old values) go.
    pub fn forget(&self, ep: &Endpoint) {
        self.logins.forget(&ep.secret_account());
        self.end_session(ep);
    }

    /// What the login adds to each request: the shared login kinds (ADR 0034 addendum 2026-12-15), the TLS files of
    /// this device, and for the server's own OAuth a valid access token (refreshed when it expired).
    fn auth_parts(
        &self,
        app: &dyn TunnelInfo,
        curl: &std::path::Path,
        secrets: &dyn SecretAccess,
        ep: &Endpoint,
        rejected: Option<&str>,
    ) -> Result<Parts, RemoteError> {
        let tls = app
            .settings()
            .mcp_remote
            .get(&ep.key)
            .map(|d| d.tls.clone())
            .unwrap_or_default();
        let mut parts = self
            .logins
            .parts(curl, secrets, &ep.secret_account(), &ep.login, &tls, true)?;
        if ep.login.auth == HttpAuth::McpOauth {
            let token = self.bearer(curl, secrets, ep, rejected)?;
            parts
                .headers
                .push(("Authorization".to_owned(), format!("Bearer {token}")));
        }
        Ok(parts)
    }

    /// The server's own OAuth: a valid access token – refreshed when it expired or the server `rejected` it. One
    /// refresh at a time, the saved tokens read again under the lock: parallel calls of one server (ADR 0068
    /// addendum 2026-12-16) would otherwise refresh with the same refresh token, and the server rotating it refuses
    /// the second one.
    fn bearer(
        &self,
        curl: &std::path::Path,
        secrets: &dyn SecretAccess,
        ep: &Endpoint,
        rejected: Option<&str>,
    ) -> Result<String, RemoteError> {
        let usable = |t: &Tokens| !t.expired(now()) && rejected.is_none_or(|r| r != t.access_token);
        let tokens = Self::tokens(secrets, ep, true)?.ok_or(RemoteError::NeedsLogin)?;
        if usable(&tokens) {
            return Ok(tokens.access_token);
        }
        let _refreshing = self.logins.refresh_lock();
        let tokens = Self::tokens(secrets, ep, true)?.ok_or(RemoteError::NeedsLogin)?;
        if usable(&tokens) {
            return Ok(tokens.access_token);
        }
        let now = now();
        let refresh = tokens.refresh_token.clone().ok_or(RemoteError::NeedsLogin)?;
        let body = pure::form(&[
            ("grant_type", "refresh_token"),
            ("refresh_token", &refresh),
            ("client_id", &tokens.client_id),
            ("resource", &ep.url),
        ]);
        let response = send(
            curl,
            &Request {
                method: "POST",
                url: tokens.token_endpoint.clone(),
                headers: vec![
                    ("Content-Type".into(), "application/x-www-form-urlencoded".into()),
                    ("Accept".into(), "application/json".into()),
                ],
                body: Some(body),
                connect_to: None,
                options: Vec::new(),
                files: Vec::new(),
            },
        )
        .map_err(RemoteError::Failed)?;
        if !response.is_success() {
            return Err(RemoteError::NeedsLogin);
        }
        let answer: Value = serde_json::from_str(&response.body).map_err(|_| RemoteError::NeedsLogin)?;
        let new = Tokens::from_answer(&answer, now, &tokens.client_id, &tokens.token_endpoint, Some(&refresh))
            .ok_or(RemoteError::NeedsLogin)?;
        Self::save_tokens(secrets, ep, &new);
        Ok(new.access_token)
    }

    fn post(
        curl: &std::path::Path,
        url: &str,
        connect_to: Option<&String>,
        login: Option<&Parts>,
        session: Option<&str>,
        body: &Value,
    ) -> Result<HttpResponse, RemoteError> {
        let mut headers = vec![
            ("Content-Type".to_owned(), "application/json".to_owned()),
            ("Accept".to_owned(), "application/json, text/event-stream".to_owned()),
            ("MCP-Protocol-Version".to_owned(), pure::PROTOCOL_VERSION.to_owned()),
        ];
        if let Some(id) = session {
            headers.push(("Mcp-Session-Id".to_owned(), id.to_owned()));
        }
        let mut request = Request {
            method: "POST",
            url: url.to_owned(),
            headers,
            body: Some(body.to_string()),
            connect_to: connect_to.cloned(),
            options: Vec::new(),
            files: Vec::new(),
        };
        if let Some(parts) = login {
            parts.clone().apply(&mut request);
        }
        send(curl, &request).map_err(RemoteError::Unreachable)
    }

    /// One JSON-RPC request; initializes the session first when needed, refreshes an expired token once and
    /// starts a new session when the server forgot the old one (404). The server unreachable or the login gone ends
    /// the session – the Data tab must not keep showing "connected" for a server that stopped answering.
    pub fn request(
        &self,
        app: &dyn TunnelInfo,
        secrets: &dyn SecretAccess,
        ep: &Endpoint,
        method: &str,
        params: &Value,
    ) -> Result<Value, RemoteError> {
        let result = self.request_in_session(app, secrets, ep, method, params);
        if let Err(RemoteError::NeedsLogin | RemoteError::TunnelDown | RemoteError::Unreachable(_)) = &result {
            self.end_session(ep);
        }
        result.map_err(|e| match e {
            RemoteError::Unreachable(text) => RemoteError::Failed(text),
            other => other,
        })
    }

    fn request_in_session(
        &self,
        app: &dyn TunnelInfo,
        secrets: &dyn SecretAccess,
        ep: &Endpoint,
        method: &str,
        params: &Value,
    ) -> Result<Value, RemoteError> {
        let curl = molecp_engine::config::Tools::curl()
            .ok_or_else(|| RemoteError::Failed("curl is not installed (MoleCP → Requirements)".into()))?;
        let (url, connect_to) = Self::target(app, ep)?;
        let mut login = self.auth_parts(app, &curl, secrets, ep, None)?;
        let oauth = ep.login.auth == HttpAuth::McpOauth;
        for attempt in 0..3 {
            let session = locked(&self.sessions).get(&ep.key).cloned();
            let session = if let Some(s) = session {
                s
            } else {
                {
                    let init = pure::initialize_request(1, &self.version);
                    let response = Self::post(&curl, &url, connect_to.as_ref(), Some(&login), None, &init)?;
                    if response.status == 401 && oauth && attempt == 0 {
                        login = self.auth_parts(app, &curl, secrets, ep, Some(&bearer_of(&login)))?;
                        continue;
                    }
                    check_status(&response)?;
                    pure::rpc_result(&response, 1).map_err(RemoteError::Failed)?;
                    let id = response.header("mcp-session-id").unwrap_or_default().to_owned();
                    let note = pure::initialized_notification();
                    let _ = Self::post(
                        &curl,
                        &url,
                        connect_to.as_ref(),
                        Some(&login),
                        Some(&id).filter(|s| !s.is_empty()).map(String::as_str),
                        &note,
                    );
                    self.open_session(ep, id.clone());
                    id
                }
            };
            let id = self.next_id.fetch_add(1, Ordering::Relaxed);
            let body = pure::rpc(id, method, params);
            let response = Self::post(
                &curl,
                &url,
                connect_to.as_ref(),
                Some(&login),
                Some(session.as_str()).filter(|s| !s.is_empty()),
                &body,
            )?;
            match response.status {
                404 if attempt < 2 => {
                    locked(&self.sessions).remove(&ep.key);
                }
                401 if oauth && attempt == 0 => {
                    login = self.auth_parts(app, &curl, secrets, ep, Some(&bearer_of(&login)))?;
                    locked(&self.sessions).remove(&ep.key);
                }
                _ => {
                    check_status(&response)?;
                    return pure::rpc_result(&response, id).map_err(RemoteError::Failed);
                }
            }
        }
        Err(RemoteError::Failed("the server keeps rejecting the session".into()))
    }

    /// `tools/list` (all pages) – saved as the tool cache for the review and the gateway.
    pub fn refresh_tools(
        &self,
        app: &dyn TunnelInfo,
        secrets: &dyn SecretAccess,
        ep: &Endpoint,
    ) -> Result<ToolCache, RemoteError> {
        let mut tools = Vec::new();
        let mut cursor: Option<String> = None;
        for _ in 0..20 {
            let params = cursor.as_ref().map_or_else(|| json!({}), |c| json!({"cursor": c}));
            let result = self.request(app, secrets, ep, "tools/list", &params)?;
            tools.extend(pure::parse_tools(&result));
            cursor = result.get("nextCursor").and_then(Value::as_str).map(str::to_owned);
            if cursor.is_none() {
                break;
            }
        }
        let cache = ToolCache {
            fetched: molecp_platform::time::local_timestamp(molecp_platform::time::unix_now()),
            tools,
        };
        self.save_tools(ep, &cache);
        Ok(cache)
    }

    pub fn call_tool(
        &self,
        app: &dyn TunnelInfo,
        secrets: &dyn SecretAccess,
        ep: &Endpoint,
        tool: &str,
        arguments: &Value,
    ) -> Result<Value, RemoteError> {
        self.request(
            app,
            secrets,
            ep,
            "tools/call",
            &json!({"name": tool, "arguments": arguments}),
        )
    }

    /// "Test Login" (the user's click): a fresh session with the login – `initialize` and `tools/list` (the tool cache
    /// is refreshed on the way, like "Fetch Tools").
    pub fn test_login(&self, app: &dyn TunnelInfo, secrets: &dyn SecretAccess, ep: &Endpoint) -> LoginTest {
        self.forget(ep);
        match self.refresh_tools(app, secrets, ep) {
            Ok(cache) => LoginTest::new(
                TestOutcome::Ok,
                format!("Login accepted – the server offers {} tools", cache.tools.len()),
            ),
            Err(RemoteError::NeedsLogin) => {
                let has_value = http_login::ready(&ep.login, http_login::state(secrets, &ep.secret_account()));
                if has_value == Some(true) {
                    LoginTest::new(
                        TestOutcome::Refused,
                        "Login refused – the server answered HTTP 401 / 403",
                    )
                } else {
                    LoginTest::missing(&ep.login, &LoginError::NeedsLogin)
                }
            }
            Err(RemoteError::LoginLocked) => LoginTest::missing(&ep.login, &LoginError::Locked),
            Err(e) => LoginTest::new(TestOutcome::Failed, e.text(ep)),
        }
    }

    /// The browser / device login of the server's kind (user's click or an approved request). `open_url` opens the
    /// system browser, `show(user code, URL)` tells the user a device code. Blocks until done (≤ 15 minutes).
    pub fn login(
        &self,
        app: &dyn TunnelInfo,
        secrets: &dyn SecretAccess,
        ep: &Endpoint,
        open_url: &dyn Fn(&str) -> Result<(), String>,
        show: &dyn Fn(&str, &str),
    ) -> Result<(), String> {
        let account = ep.secret_account();
        let result = match ep.login.auth {
            HttpAuth::McpOauth => self.login_server_oauth(app, secrets, ep, open_url),
            HttpAuth::OauthCode | HttpAuth::Oidc => self.logins.login_browser(secrets, &account, &ep.login, open_url),
            HttpAuth::OauthDevice => self.logins.login_device(secrets, &account, &ep.login, show),
            _ => Err(format!("{} has no browser login", ep.title())),
        };
        self.forget(ep);
        result
    }

    /// The server's own OAuth 2.1 (`auth: oauth`): discovery, dynamic client registration, browser with PKCE, code on
    /// a loopback listener, token exchange.
    fn login_server_oauth(
        &self,
        app: &dyn TunnelInfo,
        secrets: &dyn SecretAccess,
        ep: &Endpoint,
        open_url: &dyn Fn(&str) -> Result<(), String>,
    ) -> Result<(), String> {
        let curl = molecp_engine::config::Tools::curl().ok_or("curl is not installed (MoleCP → Requirements)")?;
        let (url, connect_to) = Self::target(app, ep).map_err(|e| e.text(ep))?;
        let get = |u: &str| -> Option<Value> {
            let same_host = connect_to.as_ref().filter(|_| pure::origin(u) == pure::origin(&url));
            let r = send(
                &curl,
                &Request {
                    method: "GET",
                    url: u.to_owned(),
                    headers: vec![("Accept".into(), "application/json".into())],
                    body: None,
                    connect_to: same_host.cloned(),
                    options: Vec::new(),
                    files: Vec::new(),
                },
            )
            .ok()?;
            r.is_success().then(|| serde_json::from_str(&r.body).ok()).flatten()
        };
        // 1. where the protected resource metadata is
        let init = pure::initialize_request(1, &self.version);
        let probe = Self::post(&curl, &url, connect_to.as_ref(), None, None, &init).map_err(|e| e.text(ep))?;
        if probe.is_success() {
            return Err(format!("{} needs no login", ep.title()));
        }
        let mut candidates = Vec::new();
        if let Some(u) = probe
            .header("www-authenticate")
            .and_then(pure::resource_metadata_url)
            .filter(|u| pure::same_origin(u, &url))
        {
            candidates.push(u);
        }
        candidates.extend(pure::resource_metadata_candidates(&url));
        let resource = candidates
            .iter()
            .find_map(|u| get(u))
            .ok_or("The MCP server does not describe its login (no protected resource metadata)")?;
        let issuer = resource
            .get("authorization_servers")
            .and_then(Value::as_array)
            .and_then(|a| a.first())
            .and_then(Value::as_str)
            .filter(|u| molecp_core::connections::is_web_url(u))
            .ok_or("The MCP server names no login server")?
            .to_owned();
        let metadata = pure::auth_server_metadata_candidates(&issuer)
            .iter()
            .find_map(|u| get(u))
            .ok_or("The login server could not be read")?;
        let server: AuthServer = pure::parse_auth_server(&metadata)?;
        // no unencrypted login endpoints behind an encrypted MCP server (ADR 0046)
        for endpoint in [
            Some(&server.authorization_endpoint),
            Some(&server.token_endpoint),
            server.registration_endpoint.as_ref(),
        ]
        .into_iter()
        .flatten()
        {
            if !pure::login_endpoint_allowed(endpoint, &ep.url) && !pure::login_endpoint_allowed(endpoint, &url) {
                return Err(format!(
                    "The login server of {} uses unencrypted http ({endpoint}) – refused; it must use https://",
                    ep.title()
                ));
            }
        }
        // 2. loopback listener, then the client: the one registered for MoleCP (`client-id`, like Claude Code's
        //    `--client-id`) or a dynamic registration with the redirect URI
        let (listener, redirect) = callback_listener(ep.login.callback_port)?;
        let same = |u: &str| {
            connect_to
                .as_ref()
                .filter(|_| pure::origin(u) == pure::origin(&url))
                .cloned()
        };
        let client_id = if let Some(id) = &ep.login.client_id {
            id.clone()
        } else {
            let registration = server
                .registration_endpoint
                .as_ref()
                .ok_or("The login server does not allow registering MoleCP (no dynamic client registration) – enter the client id registered for MoleCP in the module's login")?;
            let reg_body = json!({
                "client_name": "MoleCP",
                "redirect_uris": [redirect],
                "grant_types": ["authorization_code", "refresh_token"],
                "response_types": ["code"],
                "token_endpoint_auth_method": "none",
            });
            let reg = send(
                &curl,
                &Request {
                    method: "POST",
                    url: registration.clone(),
                    headers: vec![
                        ("Content-Type".into(), "application/json".into()),
                        ("Accept".into(), "application/json".into()),
                    ],
                    body: Some(reg_body.to_string()),
                    connect_to: same(registration),
                    options: Vec::new(),
                    files: Vec::new(),
                },
            )?;
            serde_json::from_str::<Value>(&reg.body)
                .ok()
                .and_then(|v| v.get("client_id").and_then(Value::as_str).map(str::to_owned))
                .filter(|_| reg.is_success())
                .ok_or_else(|| format!("Registering MoleCP with the login server failed (HTTP {})", reg.status))?
        };
        // 3. browser with PKCE
        let random = |n| molecp_platform::ids::random_bytes(n).map_err(|e| format!("No random numbers: {e}"));
        let verifier = pure::base64url(&random(32)?);
        let state = pure::base64url(&random(16)?);
        let challenge = pure::pkce_challenge(&verifier);
        let mut params = vec![
            ("response_type", "code"),
            ("client_id", client_id.as_str()),
            ("redirect_uri", redirect.as_str()),
            ("code_challenge", challenge.as_str()),
            ("code_challenge_method", "S256"),
            ("state", state.as_str()),
            ("resource", url.as_str()),
        ];
        // the module's scopes win over the ones the server lists (a registered client may allow fewer)
        let scope = if ep.login.scopes.is_empty() {
            resource
                .get("scopes_supported")
                .and_then(Value::as_array)
                .map(|s| s.iter().filter_map(Value::as_str).collect::<Vec<_>>().join(" "))
                .unwrap_or_default()
        } else {
            ep.login.scopes.join(" ")
        };
        if !scope.is_empty() {
            params.push(("scope", scope.as_str()));
        }
        open_url(&pure::authorize_url(&server.authorization_endpoint, &params))?;
        let code = wait_for_code(&listener, &state)?;
        // 4. token exchange
        let body = pure::form(&[
            ("grant_type", "authorization_code"),
            ("code", &code),
            ("redirect_uri", &redirect),
            ("client_id", &client_id),
            ("code_verifier", &verifier),
            ("resource", &url),
        ]);
        let response = send(
            &curl,
            &Request {
                method: "POST",
                url: server.token_endpoint.clone(),
                headers: vec![
                    ("Content-Type".into(), "application/x-www-form-urlencoded".into()),
                    ("Accept".into(), "application/json".into()),
                ],
                body: Some(body),
                connect_to: same(&server.token_endpoint),
                options: Vec::new(),
                files: Vec::new(),
            },
        )?;
        let answer: Value = serde_json::from_str(&response.body).unwrap_or(Value::Null);
        let tokens = Tokens::from_answer(&answer, now(), &client_id, &server.token_endpoint, None)
            .filter(|_| response.is_success())
            .ok_or_else(|| format!("The login server returned no token (HTTP {})", response.status))?;
        Self::save_tokens(secrets, ep, &tokens);
        self.end_session(ep);
        Ok(())
    }
}

/// Unix seconds (token expiry).
/// The access token a request was sent with (its `Authorization: Bearer` header) – after a 401 it counts as
/// rejected, a different saved one was refreshed by a parallel call meanwhile.
fn bearer_of(parts: &Parts) -> String {
    parts
        .headers
        .iter()
        .find(|(name, _)| name.eq_ignore_ascii_case("authorization"))
        .and_then(|(_, value)| value.strip_prefix("Bearer "))
        .unwrap_or_default()
        .to_owned()
}

fn now() -> u64 {
    u64::try_from(molecp_platform::time::unix_now()).unwrap_or(0)
}

fn check_status(response: &HttpResponse) -> Result<(), RemoteError> {
    match response.status {
        200..=299 => Ok(()),
        401 | 403 => Err(RemoteError::NeedsLogin),
        status => Err(RemoteError::Failed(format!("HTTP {status}"))),
    }
}

fn review_of(device: Option<&RemoteMcpSettings>, tool: &str) -> Option<Reviewed> {
    let r = device?.tools.get(tool)?;
    let access = match r.access.as_str() {
        "read" => Access::Read,
        "write" => Access::Write,
        _ => Access::Excluded, // also `blocked` of older builds
    };
    Some(Reviewed {
        fingerprint: r.fingerprint.clone(),
        access,
    })
}

/// State of every cached tool for the review in AI Assistants → Sources.
pub fn review_states(cache: &ToolCache, device: Option<&RemoteMcpSettings>) -> Vec<(RemoteTool, ToolState)> {
    cache
        .tools
        .iter()
        .map(|t| (t.clone(), ToolState::of(t, review_of(device, &t.name).as_ref())))
        .collect()
}

/// Stores the user's decision for a tool (bound to its current fingerprint).
pub fn set_review(settings: &mut Settings, key: &str, tool: &RemoteTool, access: Access) {
    let entry = settings.mcp_remote.entry(key.to_owned()).or_default();
    entry.tools.insert(
        tool.name.clone(),
        ToolReview {
            fingerprint: tool.fingerprint(),
            access: match access {
                Access::Read => "read",
                Access::Write => "write",
                Access::Excluded => "excluded",
            }
            .to_owned(),
        },
    );
}

/// Accepts connections on the loopback listener until the browser comes back with the right `state` (others get a
/// short "not for me" answer) or the time is up.
/// The loopback listener of a browser login and its redirect URI. Without `callback-port` any free port on
/// `127.0.0.1` (RFC 8252 – the login server must allow every port); with one, that port and `localhost`, the redirect
/// URI Claude Code registers with `--callback-port` (`http://localhost:<port>/callback`) – a client registered for it
/// accepts nothing else (user, 2026-12-22: "Invalid parameter: `redirect_uri`").
pub(crate) fn callback_listener(port: Option<u16>) -> Result<(TcpListener, String), String> {
    let listener = TcpListener::bind(("127.0.0.1", port.unwrap_or(0))).map_err(|e| match port {
        Some(p) if e.kind() == std::io::ErrorKind::AddrInUse => format!(
            "Port {p} for the login answer is in use – another login (Claude Code?) may wait there; finish or cancel it and try again"
        ),
        _ => format!("No local port for the login: {e}"),
    })?;
    let bound = listener.local_addr().map_err(|e| e.to_string())?.port();
    let host = if port.is_some() { "localhost" } else { "127.0.0.1" };
    Ok((listener, format!("http://{host}:{bound}/callback")))
}

pub(crate) fn wait_for_code(listener: &TcpListener, state: &str) -> Result<String, String> {
    listener.set_nonblocking(true).map_err(|e| e.to_string())?;
    let deadline = Instant::now() + Duration::from_secs(LOGIN_SECONDS);
    while Instant::now() < deadline {
        if crate::login_wait::cancelled() {
            return Err(crate::login_wait::CANCELLED.into());
        }
        match listener.accept() {
            Ok((mut stream, _)) => {
                let _ = stream.set_nonblocking(false);
                let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
                let mut buffer = [0u8; 8192];
                let n = stream.read(&mut buffer).unwrap_or(0);
                let text = String::from_utf8_lossy(&buffer[..n]);
                let first = text.lines().next().unwrap_or_default();
                let params = pure::callback_params(first);
                let reply = |status: &str, message: &str| {
                    let body = format!(
                        "<!doctype html><meta charset=utf-8><title>MoleCP</title><body style=\"font-family:-apple-system,sans-serif;padding:40px\"><h3>{message}</h3></body>"
                    );
                    format!(
                        "HTTP/1.1 {status}\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                        body.len()
                    )
                };
                match params {
                    Some(p) if p.get("state").map(String::as_str) == Some(state) => {
                        if let Some(error) = p.get("error") {
                            let _ = stream
                                .write_all(reply("200 OK", "Login cancelled – you can close this window.").as_bytes());
                            return Err(format!("Login refused: {error}"));
                        }
                        let code = p.get("code").cloned().unwrap_or_default();
                        let _ = stream.write_all(
                            reply("200 OK", "Logged in – you can close this window and return to MoleCP.").as_bytes(),
                        );
                        if code.is_empty() {
                            return Err("The login server sent no code".into());
                        }
                        return Ok(code);
                    }
                    _ => {
                        let _ = stream.write_all(reply("404 Not Found", "Not a MoleCP login").as_bytes());
                    }
                }
            }
            Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => std::thread::sleep(Duration::from_millis(200)),
            Err(e) => return Err(format!("Login listener: {e}")),
        }
    }
    Err("The login was not completed in time".into())
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    /// `callback-port` (like Claude Code's `--callback-port`): that port and `localhost` in the redirect URI; a port in
    /// use is named. Without it any free port on 127.0.0.1.
    #[test]
    fn callback_listener_ports() {
        let (any, redirect) = callback_listener(None).unwrap();
        let port = any.local_addr().unwrap().port();
        assert_eq!(redirect, format!("http://127.0.0.1:{port}/callback"));
        let busy = callback_listener(Some(port)).unwrap_err();
        assert!(busy.contains(&format!("Port {port}")), "{busy}");
        drop(any);
        let (fixed, redirect) = callback_listener(Some(port)).unwrap();
        assert_eq!(fixed.local_addr().unwrap().port(), port);
        assert_eq!(redirect, format!("http://localhost:{port}/callback"));
    }

    #[test]
    fn curl_config_quotes_and_keeps_secrets_off_argv() {
        let text = curl_config(&Request {
            method: "POST",
            url: "https://x/mcp".into(),
            headers: vec![("Authorization".into(), "Bearer a\"b\\c".into())],
            body: Some("{\"q\":\"line\nbreak\"}".into()),
            connect_to: Some("x:443:127.0.0.1:4000".into()),
            options: Vec::new(),
            files: Vec::new(),
        });
        assert!(
            text.contains("header = \"Authorization: Bearer a\\\"b\\\\c\""),
            "{text}"
        );
        assert!(
            text.contains("data-binary = \"{\\\"q\\\":\\\"line\\nbreak\\\"}\""),
            "{text}"
        );
        assert!(text.contains("proto = \"=http,https\""));
        assert!(text.contains("noproxy = \"*\""));
        assert!(text.contains("connect-to = \"x:443:127.0.0.1:4000\""));
        assert_eq!(
            text.lines().count(),
            9,
            "one option per line – a value can't start a new option"
        );
    }
}
