//! Logins of API modules (ADR 0060) and remote MCP servers (ADR 0034 addendum 2026-12-15) – one implementation for
//! both: the saved values of a module (one secret store entry, JSON – keys, tokens, passwords, client secrets, browser
//! tokens), what a login adds to a request (headers, query, cookies, curl options), OAuth client credentials kept in
//! memory, the browser (PKCE) and device-code logins. Values live only in the secret store of this device: never in
//! connections.yaml, an export, the settings file, the web view or an AI answer.
//!
//! The MCP server's own OAuth (`auth: oauth` – discovery from the server, dynamic client registration) stays in
//! `crate::remote`; it keeps its tokens in the same entry format.

use std::collections::HashMap;
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use molecp_catalog::remote::{self as pure, Tokens};
use molecp_core::connections::{ApiKeyIn, HttpAuth, HttpLogin, is_loopback_url, is_web_url};
use molecp_engine::settings::TlsFiles;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::access::{Secret, SecretAccess, StoredSecret};
use crate::client_cert::CertProblem;
use crate::remote::{self, Request};

fn locked<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

fn now() -> u64 {
    u64::try_from(molecp_platform::time::unix_now()).unwrap_or(0)
}

/// Why a login could not be added to a request.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LoginError {
    /// The value is missing, or the browser login expired.
    NeedsLogin,
    /// Saved values may exist, but stay locked / unreadable – never reported as "missing".
    Locked,
    Failed(String),
}

/// The saved login values of a module – never in files, the UI or the AI's view.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct HttpSecret {
    /// Key, token, password, client secret or AWS secret access key – by the module's `auth`.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub secret: String,
    /// AWS access key id.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub id: String,
    /// Passphrase of the client key (`mtls`).
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub cert_pass: String,
    /// Tokens of a browser / device login (`oauth-code`, `oidc`, `oauth-device`, MCP `oauth`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tokens: Option<Tokens>,
}

impl HttpSecret {
    /// A saved entry. MCP servers of builds before 2026-12-15 saved their OAuth tokens as the bare token JSON – read as
    /// such, so nobody has to log in again after the update.
    fn parse(text: &str) -> Self {
        if let Ok(tokens) = serde_json::from_str::<Tokens>(text) {
            return Self {
                tokens: Some(tokens),
                ..Self::default()
            };
        }
        if let Ok(value) = serde_json::from_str::<Self>(text) {
            return value;
        }
        // a Monitor check of builds before ADR 0070 saved its token / password / client secret as the bare value
        if text.trim_start().starts_with('{') {
            Self::default()
        } else {
            Self {
                secret: text.to_owned(),
                ..Self::default()
            }
        }
    }
}

/// The saved values of `account`. `interactive`: a locked store may prompt (the user's or an assistant's action).
pub fn read(secrets: &dyn SecretAccess, account: &str, interactive: bool) -> Result<HttpSecret, LoginError> {
    match secrets.stored_secret(account, interactive) {
        StoredSecret::Found(s) => Ok(HttpSecret::parse(s.expose())),
        StoredSecret::NotSaved => Ok(HttpSecret::default()),
        StoredSecret::Locked | StoredSecret::Unreadable => Err(LoginError::Locked),
    }
}

pub fn save(secrets: &dyn SecretAccess, account: &str, value: &HttpSecret) {
    if value == &HttpSecret::default() {
        secrets.delete(account);
    } else if let Ok(text) = serde_json::to_string(value) {
        secrets.save(account, &Secret::new(text));
    }
}

/// Saves the values the user entered. Empty fields keep the saved value; browser tokens stay unless `clear` (then
/// everything goes).
pub fn save_values(
    secrets: &dyn SecretAccess,
    account: &str,
    secret: Option<&str>,
    id: Option<&str>,
    cert_pass: Option<&str>,
    clear: bool,
) -> Result<(), String> {
    if clear {
        secrets.delete(account);
        return Ok(());
    }
    let mut saved = read(secrets, account, true).map_err(|_| locked_text())?;
    for (field, value) in [
        (&mut saved.secret, secret),
        (&mut saved.id, id),
        (&mut saved.cert_pass, cert_pass),
    ] {
        if let Some(v) = value.filter(|v| !v.is_empty()) {
            if v.chars().any(char::is_control) {
                return Err("The value contains control characters".into());
            }
            v.clone_into(field);
        }
    }
    save(secrets, account, &saved);
    Ok(())
}

fn locked_text() -> String {
    "The saved passwords stay locked – confirm the unlock prompt, then try again".into()
}

/// Which values are saved – names only, never values.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize)]
#[serde(rename_all = "camelCase")]
#[allow(clippy::struct_excessive_bools)] // a view for the UI: independent flags
pub struct SavedState {
    pub secret: bool,
    pub id: bool,
    pub cert_pass: bool,
    /// A browser / device login.
    pub tokens: bool,
}

/// `None` = locked or unreadable (never prompts).
pub fn state(secrets: &dyn SecretAccess, account: &str) -> Option<SavedState> {
    let v = read(secrets, account, false).ok()?;
    Some(SavedState {
        secret: !v.secret.is_empty(),
        id: !v.id.is_empty(),
        cert_pass: !v.cert_pass.is_empty(),
        tokens: v.tokens.is_some(),
    })
}

/// The login is complete on this device: every value the kind needs is saved (browser kinds: logged in). `None` =
/// cannot tell (locked).
pub fn ready(login: &HttpLogin, saved: Option<SavedState>) -> Option<bool> {
    let saved = match login.auth {
        HttpAuth::None | HttpAuth::Negotiate => return Some(true),
        _ => saved?,
    };
    Some(match login.auth {
        HttpAuth::OauthCode | HttpAuth::Oidc | HttpAuth::OauthDevice | HttpAuth::McpOauth => saved.tokens,
        HttpAuth::AwsSigv4 => saved.secret && saved.id,
        HttpAuth::Basic | HttpAuth::Digest | HttpAuth::Ntlm if login.user.as_deref().unwrap_or("").is_empty() => {
            saved.secret && saved.id
        }
        _ => saved.secret,
    })
}

/// The result of "Test Login" (the user's click in Connections).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum TestOutcome {
    /// The server accepted the login.
    Ok,
    /// Reached, and the login was not refused – but the answer proves nothing more (e.g. HTTP 404 on the base URL).
    Reached,
    /// The server refused the login (HTTP 401 / 403).
    Refused,
    /// Not tried or not reached: value missing, tunnel down, curl error.
    Failed,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LoginTest {
    pub outcome: TestOutcome,
    pub text: String,
}

impl LoginTest {
    pub fn new(outcome: TestOutcome, text: impl Into<String>) -> Self {
        Self {
            outcome,
            text: text.into(),
        }
    }

    /// A login that could not be added to the request.
    pub fn missing(login: &HttpLogin, e: &LoginError) -> Self {
        let text = match e {
            LoginError::NeedsLogin if login.auth.needs_browser() => "Not logged in – click Log in first".to_owned(),
            LoginError::NeedsLogin => "No value saved – enter it and click Save first".to_owned(),
            LoginError::Locked => locked_text(),
            LoginError::Failed(text) => text.clone(),
        };
        Self::new(TestOutcome::Failed, text)
    }

    /// The HTTP status of a plain request with the login.
    pub fn of_status(status: u16, what: &str) -> Self {
        match status {
            401 | 403 => Self::new(
                TestOutcome::Refused,
                format!("Login refused – {what} answered HTTP {status}"),
            ),
            200..=399 => Self::new(
                TestOutcome::Ok,
                format!("Login accepted – {what} answered HTTP {status}"),
            ),
            _ => Self::new(
                TestOutcome::Reached,
                format!("Reached – {what} answered HTTP {status}; the login was not refused"),
            ),
        }
    }
}

/// What the login adds to a request.
#[derive(Debug, Clone, Default)]
pub struct Parts {
    pub headers: Vec<(String, String)>,
    pub query: Vec<(String, String)>,
    pub cookies: Vec<(String, String)>,
    pub options: Vec<(&'static str, Option<String>)>,
    /// Certificate files written for this call (ADR 0070) – kept until curl ended.
    pub files: Vec<std::sync::Arc<molecp_platform::memfile::MemFile>>,
}

impl Parts {
    /// Adds the parts to a request built elsewhere (cookies as one header, query pairs to the URL).
    pub fn apply(mut self, request: &mut Request) {
        request.headers.append(&mut self.headers);
        if !self.cookies.is_empty() {
            let text: Vec<String> = self.cookies.iter().map(|(k, v)| format!("{k}={v}")).collect();
            request.headers.push(("Cookie".into(), text.join("; ")));
        }
        if !self.query.is_empty() {
            let pairs: Vec<String> = self
                .query
                .iter()
                .map(|(k, v)| format!("{}={}", molecp_api::request::encode(k), molecp_api::request::encode(v)))
                .collect();
            let join = if request.url.contains('?') { '&' } else { '?' };
            request.url = format!("{}{join}{}", request.url, pairs.join("&"));
        }
        request.options.append(&mut self.options);
        request.files.append(&mut self.files);
    }
}

/// The curl binary, or why there is none.
pub fn curl() -> Result<PathBuf, String> {
    molecp_engine::config::Tools::curl().ok_or_else(|| "curl is not installed (MoleCP → Requirements)".into())
}

/// Client credentials tokens in memory, by secret store account.
#[derive(Default)]
pub struct Logins {
    client_tokens: Mutex<HashMap<String, (String, Instant)>>,
    /// Held while a saved token is refreshed (ADR 0068 addendum 2026-12-16): API and remote MCP calls of one module
    /// may run at the same time, and two refreshes with one refresh token would make the second fail where the
    /// server rotates it (OAuth 2.1) – the login looked lost. The holder reads the saved tokens again first.
    refreshing: Mutex<()>,
}

impl std::fmt::Debug for Logins {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Logins").finish_non_exhaustive()
    }
}

impl Logins {
    /// One token refresh at a time (see `refreshing`).
    pub fn refresh_lock(&self) -> MutexGuard<'_, ()> {
        locked(&self.refreshing)
    }

    /// The login parts of a request for the module saved under `account`. The MCP server's own `oauth` adds only its
    /// TLS files here – its token comes from `crate::remote`.
    pub fn parts(
        &self,
        curl: &Path,
        secrets: &dyn SecretAccess,
        account: &str,
        login: &HttpLogin,
        tls: &TlsFiles,
        interactive: bool,
    ) -> Result<Parts, LoginError> {
        let needs_saved =
            !matches!(login.auth, HttpAuth::None | HttpAuth::Negotiate | HttpAuth::McpOauth) || login.client_cert;
        let secret = if needs_saved {
            read(secrets, account, interactive)?
        } else {
            HttpSecret::default()
        };
        self.parts_with(curl, secrets, account, login, tls, interactive, &secret)
    }

    /// The login parts with the given values – `parts` with the saved ones, a Monitor check's "Test" with values typed
    /// in the editor and not saved yet.
    #[allow(clippy::too_many_arguments)] // the parts of one request
    pub fn parts_with(
        &self,
        curl: &Path,
        secrets: &dyn SecretAccess,
        account: &str,
        login: &HttpLogin,
        tls: &TlsFiles,
        interactive: bool,
        secret: &HttpSecret,
    ) -> Result<Parts, LoginError> {
        let mut parts = Parts::default();
        let value = |s: &HttpSecret| -> Result<String, LoginError> {
            if s.secret.is_empty() {
                Err(LoginError::NeedsLogin)
            } else {
                Ok(s.secret.clone())
            }
        };
        match login.auth {
            HttpAuth::None | HttpAuth::McpOauth => {}
            HttpAuth::ApiKey => {
                let name = login.key_name.clone().unwrap_or_default();
                let key = value(secret)?;
                match login.key_in.unwrap_or_default() {
                    ApiKeyIn::Header => parts.headers.push((name, key)),
                    ApiKeyIn::Query => parts.query.push((name, key)),
                    ApiKeyIn::Cookie => parts.cookies.push((name, key)),
                }
            }
            HttpAuth::Bearer => parts
                .headers
                .push(("Authorization".into(), format!("Bearer {}", value(secret)?))),
            HttpAuth::Basic | HttpAuth::Digest | HttpAuth::Ntlm => {
                // the file's user, else the one this device saved (Your settings of the module)
                let user = login
                    .user
                    .clone()
                    .filter(|u| !u.is_empty())
                    .unwrap_or_else(|| secret.id.clone());
                parts.options.push(("user", Some(format!("{user}:{}", value(secret)?))));
                parts.options.push((
                    match login.auth {
                        HttpAuth::Digest => "digest",
                        HttpAuth::Ntlm => "ntlm",
                        _ => "basic",
                    },
                    None,
                ));
            }
            HttpAuth::Negotiate => {
                parts.options.push(("negotiate", None));
                parts.options.push(("user", Some(":".into())));
            }
            HttpAuth::AwsSigv4 => {
                if secret.id.is_empty() {
                    return Err(LoginError::NeedsLogin);
                }
                parts.options.push((
                    "aws-sigv4",
                    Some(format!(
                        "aws:amz:{}:{}",
                        login.region.as_deref().unwrap_or_default(),
                        login.service.as_deref().unwrap_or_default()
                    )),
                ));
                parts
                    .options
                    .push(("user", Some(format!("{}:{}", secret.id, value(secret)?))));
            }
            HttpAuth::OauthClient => {
                let token = self.client_token(curl, account, login, &value(secret)?)?;
                parts.headers.push(("Authorization".into(), format!("Bearer {token}")));
            }
            HttpAuth::OauthCode | HttpAuth::Oidc | HttpAuth::OauthDevice => {
                let tokens = secret.tokens.clone().ok_or(LoginError::NeedsLogin)?;
                let token = if tokens.expired(now()) {
                    let _refreshing = self.refresh_lock();
                    // a parallel call may have refreshed while this one waited
                    let current = read(secrets, account, interactive)?;
                    let tokens = current.tokens.clone().ok_or(LoginError::NeedsLogin)?;
                    if tokens.expired(now()) {
                        let fresh = refresh(curl, &tokens, &current.secret)?;
                        let mut saved_again = current;
                        saved_again.tokens = Some(fresh.clone());
                        save(secrets, account, &saved_again);
                        fresh.access_token
                    } else {
                        tokens.access_token
                    }
                } else {
                    tokens.access_token
                };
                parts.headers.push(("Authorization".into(), format!("Bearer {token}")));
            }
        }
        let tls_parts = crate::client_cert::shared()
            .parts(secrets, tls, login.client_cert, &secret.cert_pass, interactive)
            .map_err(|e| match e {
                CertProblem::Locked => LoginError::Locked,
                CertProblem::Failed(text) => LoginError::Failed(text),
            })?;
        parts.options.extend(tls_parts.options);
        parts.files.extend(tls_parts.files);
        Ok(parts)
    }

    /// OAuth 2 client credentials, kept in memory until 30 s before it expires.
    fn client_token(&self, curl: &Path, account: &str, login: &HttpLogin, secret: &str) -> Result<String, LoginError> {
        if let Some((token, until)) = locked(&self.client_tokens).get(account)
            && Instant::now() < *until
        {
            return Ok(token.clone());
        }
        let (token, seconds) = oauth_token(
            curl,
            login.token_url.as_deref().unwrap_or_default(),
            login.client_id.as_deref().unwrap_or_default(),
            secret,
            &login.scopes.join(" "),
        )
        .map_err(|e| LoginError::Failed(format!("login: {e}")))?;
        let until = Instant::now() + Duration::from_secs(u64::try_from(seconds - 30).unwrap_or(0).max(1));
        locked(&self.client_tokens).insert(account.to_owned(), (token.clone(), until));
        Ok(token)
    }

    /// The user changed or removed the login: forget cached tokens.
    pub fn forget(&self, account: &str) {
        locked(&self.client_tokens).remove(account);
    }

    /// Browser login with PKCE (`oauth-code`, `oidc` – on the user's click or an approved request). The redirect goes
    /// to a loopback listener; the tokens are saved in the secret store.
    pub fn login_browser(
        &self,
        secrets: &dyn SecretAccess,
        account: &str,
        login: &HttpLogin,
        open_url: &dyn Fn(&str) -> Result<(), String>,
    ) -> Result<(), String> {
        let curl = curl()?;
        let (authorize, token_url) = endpoints_of(&curl, login)?;
        let client_id = login.client_id.clone().unwrap_or_default();
        let mut saved = read(secrets, account, true).map_err(|_| locked_text())?;
        let listener = TcpListener::bind("127.0.0.1:0").map_err(|e| format!("No local port for the login: {e}"))?;
        let port = listener.local_addr().map_err(|e| e.to_string())?.port();
        let redirect = format!("http://127.0.0.1:{port}/callback");
        let random = |n| molecp_platform::ids::random_bytes(n).map_err(|e| format!("No random numbers: {e}"));
        let verifier = pure::base64url(&random(32)?);
        let state = pure::base64url(&random(16)?);
        let challenge = pure::pkce_challenge(&verifier);
        let scope = if login.scopes.is_empty() && login.auth == HttpAuth::Oidc {
            "openid".to_owned()
        } else {
            login.scopes.join(" ")
        };
        let mut params = vec![
            ("response_type", "code"),
            ("client_id", client_id.as_str()),
            ("redirect_uri", redirect.as_str()),
            ("code_challenge", challenge.as_str()),
            ("code_challenge_method", "S256"),
            ("state", state.as_str()),
        ];
        if !scope.is_empty() {
            params.push(("scope", scope.as_str()));
        }
        open_url(&pure::authorize_url(&authorize, &params))?;
        let code = remote::wait_for_code(&listener, &state)?;
        let mut pairs = vec![
            ("grant_type", "authorization_code"),
            ("code", code.as_str()),
            ("redirect_uri", redirect.as_str()),
            ("client_id", client_id.as_str()),
            ("code_verifier", verifier.as_str()),
        ];
        if !saved.secret.is_empty() {
            pairs.push(("client_secret", saved.secret.as_str()));
        }
        let tokens = token_request(&curl, &token_url, &client_id, &pairs, None).map_err(|e| failed_text(&e))?;
        saved.tokens = Some(tokens);
        save(secrets, account, &saved);
        Ok(())
    }

    /// Device code login (`oauth-device`): `show(user code, verification URL)` tells the user, then the token
    /// endpoint is polled until the user confirmed (≤ the code's lifetime, at most 15 minutes).
    pub fn login_device(
        &self,
        secrets: &dyn SecretAccess,
        account: &str,
        login: &HttpLogin,
        show: &dyn Fn(&str, &str),
    ) -> Result<(), String> {
        let curl = curl()?;
        let client_id = login.client_id.clone().unwrap_or_default();
        let token_url = login.token_url.clone().unwrap_or_default();
        let scope = login.scopes.join(" ");
        let mut pairs = vec![("client_id", client_id.as_str())];
        if !scope.is_empty() {
            pairs.push(("scope", scope.as_str()));
        }
        let answer = post_form(&curl, login.device_url.as_deref().unwrap_or_default(), &pairs)
            .map_err(|e| failed_text(&e))?
            .1;
        let field = |k: &str| answer.get(k).and_then(Value::as_str).map(str::to_owned);
        let (Some(device_code), Some(user_code)) = (field("device_code"), field("user_code")) else {
            return Err("The device login endpoint sent no code".into());
        };
        let uri = field("verification_uri_complete")
            .or_else(|| field("verification_uri"))
            .filter(|u| is_web_url(u))
            .ok_or("The device login endpoint sent no verification URL")?;
        show(&user_code, &uri);
        let mut interval = answer.get("interval").and_then(Value::as_u64).unwrap_or(5).clamp(1, 60);
        let lifetime = answer.get("expires_in").and_then(Value::as_u64).unwrap_or(600).min(900);
        let deadline = Instant::now() + Duration::from_secs(lifetime);
        while Instant::now() < deadline {
            crate::login_wait::sleep(Duration::from_secs(interval))?;
            let pairs = [
                ("grant_type", "urn:ietf:params:oauth:grant-type:device_code"),
                ("device_code", device_code.as_str()),
                ("client_id", client_id.as_str()),
            ];
            let (status, answer) = post_form(&curl, &token_url, &pairs).map_err(|e| failed_text(&e))?;
            match answer.get("error").and_then(Value::as_str) {
                Some("authorization_pending") => {}
                Some("slow_down") => interval = (interval + 5).min(60),
                Some(other) => return Err(format!("Login refused: {other}")),
                None if (200..300).contains(&status) => {
                    let tokens = Tokens::from_answer(&answer, now(), &client_id, &token_url, None)
                        .ok_or("The login server returned no token")?;
                    let mut saved = read(secrets, account, true).map_err(|_| locked_text())?;
                    saved.tokens = Some(tokens);
                    save(secrets, account, &saved);
                    return Ok(());
                }
                None => return Err(format!("The login server answered HTTP {status}")),
            }
        }
        Err("The login was not completed in time".into())
    }
}

fn failed_text(e: &LoginError) -> String {
    match e {
        LoginError::NeedsLogin => "The login server refused the login".into(),
        LoginError::Locked => locked_text(),
        LoginError::Failed(text) => text.clone(),
    }
}

/// The authorization and token endpoints: from the module, or from the OIDC / OAuth discovery document.
fn endpoints_of(curl: &Path, login: &HttpLogin) -> Result<(String, String), String> {
    if let (Some(a), Some(t)) = (&login.authorization_url, &login.token_url) {
        return Ok((a.clone(), t.clone()));
    }
    let discovery = login
        .discovery_url
        .as_deref()
        .ok_or("The module names no login endpoints")?;
    let response = remote::send(
        curl,
        &Request {
            method: "GET",
            url: discovery.to_owned(),
            headers: vec![("Accept".into(), "application/json".into())],
            body: None,
            connect_to: None,
            options: Vec::new(),
            files: Vec::new(),
        },
    )?;
    let metadata: Value = serde_json::from_str(&response.body)
        .ok()
        .filter(|_| response.is_success())
        .ok_or("The discovery document could not be read")?;
    let server = pure::parse_auth_server(&metadata)?;
    for url in [&server.authorization_endpoint, &server.token_endpoint] {
        if !(url.to_ascii_lowercase().starts_with("https://") || is_loopback_url(url)) {
            return Err(format!(
                "The login server uses unencrypted http ({url}) – refused; it must use https://"
            ));
        }
    }
    Ok((server.authorization_endpoint, server.token_endpoint))
}

fn post_form(curl: &Path, url: &str, pairs: &[(&str, &str)]) -> Result<(u16, Value), LoginError> {
    let response = remote::send(
        curl,
        &Request {
            method: "POST",
            url: url.to_owned(),
            headers: vec![
                ("Content-Type".into(), "application/x-www-form-urlencoded".into()),
                ("Accept".into(), "application/json".into()),
            ],
            body: Some(pure::form(pairs)),
            connect_to: None,
            options: Vec::new(),
            files: Vec::new(),
        },
    )
    .map_err(|e| LoginError::Failed(format!("login: {e}")))?;
    Ok((
        response.status,
        serde_json::from_str(&response.body).unwrap_or(Value::Null),
    ))
}

fn token_request(
    curl: &Path,
    token_url: &str,
    client_id: &str,
    pairs: &[(&str, &str)],
    previous: Option<&str>,
) -> Result<Tokens, LoginError> {
    let (status, answer) = post_form(curl, token_url, pairs)?;
    if !(200..300).contains(&status) {
        return Err(LoginError::NeedsLogin);
    }
    Tokens::from_answer(&answer, now(), client_id, token_url, previous).ok_or(LoginError::NeedsLogin)
}

fn refresh(curl: &Path, tokens: &Tokens, client_secret: &str) -> Result<Tokens, LoginError> {
    let refresh = tokens.refresh_token.clone().ok_or(LoginError::NeedsLogin)?;
    let mut pairs = vec![
        ("grant_type", "refresh_token"),
        ("refresh_token", refresh.as_str()),
        ("client_id", tokens.client_id.as_str()),
    ];
    if !client_secret.is_empty() {
        pairs.push(("client_secret", client_secret));
    }
    token_request(curl, &tokens.token_endpoint, &tokens.client_id, &pairs, Some(&refresh))
}

/// OAuth 2 client credentials: the access token and its lifetime in seconds (default 300) – API / MCP module logins
/// and Monitor checks (ADR 0070).
pub fn oauth_token(
    curl: &std::path::Path,
    token_url: &str,
    client_id: &str,
    secret: &str,
    scope: &str,
) -> Result<(String, i64), String> {
    let mut pairs = vec![
        ("grant_type", "client_credentials"),
        ("client_id", client_id),
        ("client_secret", secret),
    ];
    if !scope.is_empty() {
        pairs.push(("scope", scope));
    }
    let request = Request {
        method: "POST",
        url: token_url.to_owned(),
        headers: vec![
            ("Content-Type".into(), "application/x-www-form-urlencoded".into()),
            ("Accept".into(), "application/json".into()),
        ],
        body: Some(molecp_catalog::remote::form(&pairs)),
        connect_to: None,
        options: Vec::new(),
        files: Vec::new(),
    };
    let response = remote::send(curl, &request)?;
    if !(200..300).contains(&response.status) {
        return Err(format!("the token endpoint answered {}", response.status));
    }
    let json: Value = serde_json::from_str(&response.body).map_err(|_| "the token answer is no JSON".to_owned())?;
    let token = json
        .get("access_token")
        .and_then(Value::as_str)
        .filter(|t| !t.is_empty() && !t.chars().any(char::is_control))
        .ok_or("the token answer has no access_token")?;
    let seconds = json
        .get("expires_in")
        .and_then(Value::as_i64)
        .unwrap_or(300)
        .clamp(30, 86_400);
    Ok((token.to_owned(), seconds))
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn reads_tokens_of_former_mcp_entries() {
        let tokens =
            r#"{"access_token":"a","refresh_token":"r","expires_at":1,"client_id":"c","token_endpoint":"https://t"}"#;
        let old = HttpSecret::parse(tokens);
        assert_eq!(old.tokens.map(|t| t.access_token), Some("a".to_owned()));
        assert!(old.secret.is_empty());
        let new = HttpSecret::parse(r#"{"secret":"s","certPass":"p"}"#);
        assert_eq!(
            (new.secret.as_str(), new.cert_pass.as_str(), new.tokens),
            ("s", "p", None)
        );
        // a Monitor check's bare value of builds before ADR 0070 is its secret; broken JSON stays empty
        assert_eq!(HttpSecret::parse("not json").secret, "not json");
        assert_eq!(HttpSecret::parse("{broken"), HttpSecret::default());
    }

    #[test]
    fn test_outcomes() {
        assert_eq!(LoginTest::of_status(200, "GET /").outcome, TestOutcome::Ok);
        assert_eq!(LoginTest::of_status(302, "GET /").outcome, TestOutcome::Ok);
        assert_eq!(LoginTest::of_status(401, "GET /").outcome, TestOutcome::Refused);
        assert_eq!(LoginTest::of_status(403, "GET /").outcome, TestOutcome::Refused);
        assert_eq!(LoginTest::of_status(404, "GET /").outcome, TestOutcome::Reached);
        let bearer = HttpLogin {
            auth: HttpAuth::Bearer,
            ..HttpLogin::default()
        };
        assert!(
            LoginTest::missing(&bearer, &LoginError::NeedsLogin)
                .text
                .contains("Save")
        );
    }

    #[test]
    fn ready_by_kind() {
        let login = |auth| HttpLogin {
            auth,
            ..HttpLogin::default()
        };
        let saved = |secret, id, tokens| {
            Some(SavedState {
                secret,
                id,
                cert_pass: false,
                tokens,
            })
        };
        assert_eq!(ready(&login(HttpAuth::None), None), Some(true));
        assert_eq!(ready(&login(HttpAuth::Bearer), None), None);
        assert_eq!(ready(&login(HttpAuth::Bearer), saved(true, false, false)), Some(true));
        assert_eq!(
            ready(&login(HttpAuth::AwsSigv4), saved(true, false, false)),
            Some(false)
        );
        assert_eq!(ready(&login(HttpAuth::McpOauth), saved(false, false, true)), Some(true));
        assert_eq!(ready(&login(HttpAuth::Oidc), saved(true, false, false)), Some(false));
        // basic without a user in the file: this device saves the user name too
        assert_eq!(ready(&login(HttpAuth::Basic), saved(true, false, false)), Some(false));
        assert_eq!(ready(&login(HttpAuth::Basic), saved(true, true, false)), Some(true));
        let fixed = HttpLogin {
            auth: HttpAuth::Basic,
            user: Some("dev".into()),
            ..HttpLogin::default()
        };
        assert_eq!(ready(&fixed, saved(true, false, false)), Some(true));
    }

    #[test]
    fn parts_go_to_header_query_cookie() {
        let mut request = Request {
            method: "GET",
            url: "https://api.example/x?a=1".into(),
            ..Request::default()
        };
        Parts {
            headers: vec![("X-Key".into(), "k".into())],
            query: vec![("key".into(), "a b".into())],
            cookies: vec![("s".into(), "1".into()), ("t".into(), "2".into())],
            options: vec![("digest", None)],
            files: Vec::new(),
        }
        .apply(&mut request);
        assert_eq!(request.url, "https://api.example/x?a=1&key=a%20b");
        assert!(request.headers.contains(&("Cookie".into(), "s=1; t=2".into())));
        assert!(request.headers.contains(&("X-Key".into(), "k".into())));
        assert_eq!(request.options.len(), 1);
    }
}
