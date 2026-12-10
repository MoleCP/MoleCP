//! API modules (ADR 0060): the stored description (`catalog/api-<connection id>@<module>.json`, loaded from a URL or
//! uploaded – refreshed only on the user's click), the device review, the login of each kind and the requests over
//! the system `curl` (config on stdin, ADR 0034 – secrets never in argv). The rules (descriptions, request building,
//! exclusions, answer texts) are pure in `molecp-api`; the approvals and the tunnel live in the control socket.
//!
//! Order of an `api_call`: API and operation visible → request built from declared parameters only → last check of
//! the **built** request against every exclusion (`molecp_api::request::excluded_by`) → rate limit → (control:
//! write approval, tunnel) → login added → curl. An excluded operation gets the same answer as an unknown one.

use std::collections::{BTreeMap, HashMap, VecDeque};
use std::net::TcpListener;
use std::path::PathBuf;
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use molecp_api::request::{self, BaseUrl, Built, CallError};
use molecp_api::rules::{self as api_rules, Access, OpState, Reviewed, TeamRules};
use molecp_api::spec::{self as api_spec, ApiSpec, Operation};
use molecp_api::tools;
use molecp_catalog::remote::{self as pure, Tokens};
use molecp_core::connections::{ApiAuth, ApiKeyIn, ApiModule, ModuleKind, is_loopback_url, is_web_url};
use molecp_core::models::{AiAccess, ForwardKind};
use molecp_engine::servers::Catalog;
use molecp_engine::settings::{ApiModuleSettings, Settings, ToolReview};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

use crate::access::{Secret, SecretAccess, StoredSecret, TunnelInfo, TunnelStatus};
use crate::remote::{self, Request};

/// Answer text handed to the assistant at most (ADR 0060 default).
pub const MAX_ANSWER: usize = 2 * 1024 * 1024;
/// Calls per module and minute – protects paid APIs and quotas.
pub const RATE_PER_MINUTE: usize = 60;
/// Largest description loaded from a URL or a file.
const MAX_SPEC_BYTES: usize = molecp_api::yaml::MAX_BYTES;

fn locked<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

fn now() -> u64 {
    u64::try_from(molecp_platform::time::unix_now()).unwrap_or(0)
}

// MARK: endpoints

/// One `api` module of a connection.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ApiEndpoint {
    /// `<connection id>/<module name>` – key of settings, secret store account and catalog file.
    pub key: String,
    /// `<connection name>/<module name>` – what assistants name (`api_list`).
    pub id: String,
    pub connection: String,
    pub module: ApiModule,
    /// Through a tunnel of the connection: server id, forward index and the module's tunnel key (ADR 0033).
    pub tunnel: Option<(String, usize, String)>,
}

impl ApiEndpoint {
    pub fn title(&self) -> String {
        format!("{} · {}", self.connection, self.module.name)
    }

    pub fn secret_account(&self) -> String {
        format!("api {}", self.key)
    }
}

/// Every `api` module of the loaded connections.
pub fn endpoints(catalog: &Catalog) -> Vec<ApiEndpoint> {
    let mut list = Vec::new();
    for c in &catalog.file.connections {
        for m in &c.modules {
            let ModuleKind::Api(api) = &m.kind else { continue };
            let tunnel = api.local_port.and_then(|_| {
                let server = catalog.server(c.name())?;
                let index = server
                    .forwards
                    .iter()
                    .position(|f| f.kind == ForwardKind::Api && f.name.as_deref() == Some(api.name.as_str()))?;
                Some((server.id.clone(), index, server.tunnel_key(index)?))
            });
            list.push(ApiEndpoint {
                key: format!("{}/{}", c.id, api.name),
                id: format!("{}/{}", c.name(), api.name),
                connection: c.name().to_owned(),
                module: api.clone(),
                tunnel,
            });
        }
    }
    list
}

pub fn endpoint(catalog: &Catalog, key: &str) -> Option<ApiEndpoint> {
    endpoints(catalog).into_iter().find(|e| e.key == key)
}

// MARK: stored description and secrets

/// The description in the data catalog: the normalized model plus where it came from.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StoredSpec {
    /// The URL it was loaded from, or `file <name>` for an upload.
    pub source: String,
    /// Local time of loading.
    pub loaded: String,
    /// SHA-256 of the original bytes.
    pub sha256: String,
    pub bytes: usize,
    pub spec: ApiSpec,
}

/// The saved login values of a module (one secret store entry, JSON) – never in files, the UI or the AI's view.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct ApiSecret {
    /// Key, token, password, client secret or AWS secret access key – by the module's `auth`.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub secret: String,
    /// AWS access key id.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub id: String,
    /// Passphrase of the client key (`mtls`).
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub cert_pass: String,
    /// Tokens of a browser / device login (`oauth-code`, `oidc`, `oauth-device`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tokens: Option<Tokens>,
}

/// Why a request could not be sent.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ApiError {
    /// The login value is missing (or the browser login expired).
    NeedsLogin,
    /// Saved values exist maybe, but stay locked / unreadable – never reported as "missing".
    LoginLocked,
    TunnelDown,
    Failed(String),
}

impl ApiError {
    pub fn text(&self, ep: &ApiEndpoint) -> String {
        match self {
            Self::NeedsLogin if needs_browser(ep.module.auth) => format!(
                "{}: not logged in – ask the user to log in in MoleCP (Settings → Connections → the API module)",
                ep.title()
            ),
            Self::NeedsLogin => format!(
                "{}: the login value is not saved – ask the user to enter it in MoleCP (Settings → Connections → the \
                 API module)",
                ep.title()
            ),
            Self::LoginLocked => format!(
                "{}: the saved login could not be read – the saved passwords in MoleCP stay locked (unlock prompt \
                 cancelled); ask the user to confirm the prompt, then try again",
                ep.title()
            ),
            Self::TunnelDown => format!("{}: the tunnel of {} is not connected", ep.title(), ep.connection),
            Self::Failed(text) => format!("{}: {text}", ep.title()),
        }
    }
}

/// Kinds whose login runs in the browser / with a device code (on the user's click).
pub fn needs_browser(auth: ApiAuth) -> bool {
    matches!(auth, ApiAuth::OauthCode | ApiAuth::Oidc | ApiAuth::OauthDevice)
}

/// The device settings of a module.
pub fn device(settings: &Settings, ep: &ApiEndpoint) -> ApiModuleSettings {
    settings.api_modules.get(&ep.key).cloned().unwrap_or_default()
}

/// The review of every operation (team rules first, then this device's decisions).
pub fn review_states(spec: &ApiSpec, ep: &ApiEndpoint, device: &ApiModuleSettings) -> Vec<OpState> {
    let team = TeamRules::parse(&ep.module.exclude, &ep.module.include).unwrap_or_default();
    let review: BTreeMap<String, Reviewed> = device
        .operations
        .iter()
        .map(|(id, r)| {
            (
                id.clone(),
                Reviewed {
                    fingerprint: r.fingerprint.clone(),
                    access: r.access.clone(),
                },
            )
        })
        .collect();
    api_rules::states(&spec.operations, &team, &review)
}

/// Stores the user's decision for an operation (bound to its current fingerprint).
pub fn set_review(settings: &mut Settings, key: &str, op: &Operation, access: Access) {
    settings
        .api_modules
        .entry(key.to_owned())
        .or_default()
        .operations
        .insert(
            op.id.clone(),
            ToolReview {
                fingerprint: op.fingerprint.clone(),
                access: access.as_str().to_owned(),
            },
        );
}

/// A request that passed every check and may be sent (after the control socket's approvals).
#[derive(Debug, Clone)]
pub struct Prepared {
    pub endpoint: ApiEndpoint,
    pub operation: Operation,
    pub access: Access,
    pub built: Built,
}

/// Why an `api_call` stops before anything is sent.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Refused {
    /// Unknown or not offered – the neutral answer, nothing recorded beyond the error.
    NotAvailable(String),
    /// Excluded (team rule, review, not reviewed, built request on an excluded route) – the neutral answer; the
    /// reason goes only into the activity log (ADR 0060). `(answer, reason, request label)`.
    Excluded(String, String, String),
    /// The assistant's arguments are wrong, the description is missing, the rate limit – a plain error text.
    Error(String),
}

/// Answer of `api_list` / `api_describe`: text, error flag and an exclusion reason for the log.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ToolAnswer {
    pub text: String,
    pub is_error: bool,
    pub excluded: Option<String>,
}

/// Visible operations (with what the assistant may do) and excluded ones (with the reason).
type Split<'a> = (Vec<(&'a Operation, Access)>, Vec<(&'a Operation, String)>);

// MARK: the store

/// Stored descriptions, the rate limit and short-lived client-credential tokens.
pub struct Apis {
    cache_dir: PathBuf,
    calls: Mutex<HashMap<String, VecDeque<Instant>>>,
    client_tokens: Mutex<HashMap<String, (String, Instant)>>,
}

impl std::fmt::Debug for Apis {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Apis")
            .field("cache_dir", &self.cache_dir)
            .finish_non_exhaustive()
    }
}

impl Apis {
    pub fn new(cache_dir: PathBuf) -> Self {
        Self {
            cache_dir,
            calls: Mutex::new(HashMap::new()),
            client_tokens: Mutex::new(HashMap::new()),
        }
    }

    fn spec_path(&self, key: &str) -> PathBuf {
        let name: String = key
            .chars()
            .map(|c| {
                if c.is_ascii_alphanumeric() || c == '-' || c == '_' || c == '.' {
                    c
                } else {
                    '@'
                }
            })
            .collect();
        self.cache_dir.join(format!("api-{name}.json"))
    }

    /// The stored description (`None` = not loaded yet or unreadable).
    pub fn stored(&self, ep: &ApiEndpoint) -> Option<StoredSpec> {
        std::fs::read_to_string(self.spec_path(&ep.key))
            .ok()
            .and_then(|t| serde_json::from_str(&t).ok())
    }

    /// Reads a description (JSON or YAML) and stores it in the data catalog. Nothing is stored when it cannot be read.
    pub fn store_text(&self, ep: &ApiEndpoint, source: &str, text: &str) -> Result<StoredSpec, String> {
        if text.len() > MAX_SPEC_BYTES {
            return Err(format!(
                "The description is larger than {} MB",
                MAX_SPEC_BYTES / 1024 / 1024
            ));
        }
        let spec = api_spec::parse(text)?;
        let stored = StoredSpec {
            source: source.to_owned(),
            loaded: molecp_platform::time::local_timestamp(molecp_platform::time::unix_now()),
            sha256: api_spec::sha256_hex(text.as_bytes()),
            bytes: text.len(),
            spec,
        };
        let json = serde_json::to_string(&stored).map_err(|e| e.to_string())?;
        molecp_platform::fs::create_private_dir(&self.cache_dir).map_err(|e| e.to_string())?;
        molecp_platform::fs::write_private(&self.spec_path(&ep.key), json.as_bytes())
            .map_err(|e| format!("The description could not be saved: {e}"))?;
        Ok(stored)
    }

    /// Removes the stored description (the module was removed, or "Remove Description").
    pub fn remove(&self, ep: &ApiEndpoint) {
        let _ = std::fs::remove_file(self.spec_path(&ep.key));
    }

    /// "Load from URL" (the user's click): the module's `spec` – a URL or a path on the API – with the module's login,
    /// through its tunnel. A URL on another host gets no login.
    pub fn load_from_url(
        &self,
        app: &dyn TunnelInfo,
        secrets: &dyn SecretAccess,
        ep: &ApiEndpoint,
    ) -> Result<StoredSpec, String> {
        let spec = ep.module.spec.as_deref().unwrap_or_default();
        if spec.is_empty() || ep.module.spec_is_file() {
            return Err("The module loads its description from a file – use “Upload File…”".into());
        }
        let curl = curl().map_err(|e| e.text(ep))?;
        let base = BaseUrl::parse(&ep.module.base_url)?;
        let (target, connect_to) = target(app, ep, &base).map_err(|e| e.text(ep))?;
        let (url, own) = if spec.starts_with('/') {
            (format!("{}{spec}", target.origin()), true)
        } else {
            let own = pure::origin(spec) == Some(base.origin());
            (spec.to_owned(), own)
        };
        let mut request = Request {
            method: "GET",
            url,
            headers: vec![(
                "Accept".into(),
                "application/json, application/yaml, text/yaml, */*".into(),
            )],
            body: None,
            connect_to: if own { connect_to } else { None },
            options: Vec::new(),
        };
        if own {
            let device = device(&app.settings(), ep);
            let login = self.login(&curl, secrets, ep, &device, true).map_err(|e| e.text(ep))?;
            login.apply(&mut request);
        }
        let response = remote::send(&curl, &request).map_err(|e| format!("{}: {e}", ep.title()))?;
        if !response.is_success() {
            return Err(format!(
                "{}: the description answered HTTP {}",
                ep.title(),
                response.status
            ));
        }
        self.store_text(ep, spec, &response.body)
    }

    // MARK: AI view

    /// Modules an assistant may use: `ai` not off and the module not switched off on this device; `auto` ones are
    /// listed, `named` ones only when the assistant names them (like databases).
    fn usable(catalog: &Catalog, settings: &Settings) -> Vec<ApiEndpoint> {
        endpoints(catalog)
            .into_iter()
            .filter(|e| e.module.ai != AiAccess::Off && !settings.module_off(&e.connection, &e.module.name))
            .collect()
    }

    /// Operations an assistant sees of a module (with what it may do), and the excluded ones with their reason.
    fn visible<'a>(spec: &'a ApiSpec, ep: &ApiEndpoint, settings: &Settings) -> Split<'a> {
        let device = device(settings, ep);
        let states = review_states(spec, ep, &device);
        let mut visible = Vec::new();
        let mut excluded = Vec::new();
        for (op, state) in spec.operations.iter().zip(&states) {
            match api_rules::offered(state, device.write_access) {
                Some(access) => visible.push((op, access)),
                None => excluded.push((
                    op,
                    state
                        .excluded_by
                        .as_ref()
                        .map_or_else(|| "write access off".to_owned(), api_rules::ExcludedBy::text),
                )),
            }
        }
        (visible, excluded)
    }

    /// The three API tools while at least one operation is visible; `api_call` mentions approvals when a write
    /// operation is offered.
    pub fn tools(&self, catalog: &Catalog, settings: &Settings) -> Vec<Value> {
        let mut any = false;
        let mut writes = false;
        for ep in Self::usable(catalog, settings) {
            if let Some(stored) = self.stored(&ep) {
                let (visible, _) = Self::visible(&stored.spec, &ep, settings);
                any |= !visible.is_empty();
                writes |= visible.iter().any(|(_, a)| *a == Access::Write);
            }
        }
        if any { tools::tools(writes) } else { Vec::new() }
    }

    /// Visible operations of `auto` modules (`find_data` ranking, Data Catalog for the AI).
    pub fn find(&self, catalog: &Catalog, settings: &Settings, keywords: &str) -> Vec<(String, String)> {
        let q = molecp_core::search::SearchQuery::words(keywords);
        let mut hits = Vec::new();
        for ep in Self::usable(catalog, settings)
            .into_iter()
            .filter(|e| e.module.ai == AiAccess::Auto)
        {
            let Some(stored) = self.stored(&ep) else { continue };
            let (visible, _) = Self::visible(&stored.spec, &ep, settings);
            for (op, _) in visible {
                let tags = op.tags.join(" ");
                if q.matches(&[op.id.as_str(), op.path.as_str(), op.summary.as_str(), tags.as_str()]) {
                    hits.push((ep.id.clone(), format!("{} {} – {}", op.id, op.label(), op.summary)));
                }
            }
        }
        hits
    }

    /// `api_list` and `api_describe`.
    pub fn answer(&self, catalog: &Catalog, settings: &Settings, name: &str, arguments: &Value) -> ToolAnswer {
        let text = |t: String, is_error: bool| ToolAnswer {
            text: t,
            is_error,
            excluded: None,
        };
        let arg = |k: &str| {
            arguments
                .get(k)
                .and_then(Value::as_str)
                .unwrap_or_default()
                .trim()
                .to_owned()
        };
        let usable = Self::usable(catalog, settings);
        match name {
            "api_list" => {
                let wanted = arg("api");
                let chosen: Vec<&ApiEndpoint> = usable
                    .iter()
                    .filter(|e| {
                        if wanted.is_empty() {
                            e.module.ai == AiAccess::Auto
                        } else {
                            e.id == wanted
                        }
                    })
                    .collect();
                if !wanted.is_empty() && chosen.is_empty() {
                    return text(
                        format!("Unknown API: {wanted} – api_list without `api` shows the APIs."),
                        true,
                    );
                }
                let stored: Vec<(&ApiEndpoint, StoredSpec)> = chosen
                    .into_iter()
                    .filter_map(|e| self.stored(e).map(|s| (e, s)))
                    .collect();
                let listed: Vec<tools::Listed<'_>> = stored
                    .iter()
                    .map(|(e, s)| tools::Listed {
                        id: e.id.clone(),
                        spec: &s.spec,
                        operations: Self::visible(&s.spec, e, settings).0,
                    })
                    .filter(|l| !l.operations.is_empty())
                    .collect();
                text(tools::list_text(&listed, &arg("search")), false)
            }
            "api_describe" => {
                let (api, operation) = (arg("api"), arg("operation"));
                let Some(ep) = usable.iter().find(|e| e.id == api) else {
                    return text(format!("Unknown API: {api} – api_list shows the APIs."), true);
                };
                let Some(stored) = self.stored(ep) else {
                    return text(not_loaded(ep), true);
                };
                let (visible, excluded) = Self::visible(&stored.spec, ep, settings);
                if let Some((op, access)) = visible.iter().find(|(o, _)| o.id == operation) {
                    return text(tools::describe_text(&ep.id, &stored.spec, op, *access), false);
                }
                ToolAnswer {
                    text: tools::not_available(&operation),
                    is_error: true,
                    excluded: excluded
                        .iter()
                        .find(|(o, _)| o.id == operation)
                        .map(|(_, why)| why.clone()),
                }
            }
            _ => text(format!("Unknown tool: {name}"), true),
        }
    }

    /// Every check of an `api_call` before approvals: visibility, building, the built request against all exclusions,
    /// the rate limit.
    pub fn prepare(&self, catalog: &Catalog, settings: &Settings, arguments: &Value) -> Result<Prepared, Refused> {
        let arg = |k: &str| {
            arguments
                .get(k)
                .and_then(Value::as_str)
                .unwrap_or_default()
                .trim()
                .to_owned()
        };
        let (api, operation) = (arg("api"), arg("operation"));
        let Some(ep) = Self::usable(catalog, settings).into_iter().find(|e| e.id == api) else {
            return Err(Refused::Error(format!("Unknown API: {api} – api_list shows the APIs.")));
        };
        let Some(stored) = self.stored(&ep) else {
            return Err(Refused::Error(not_loaded(&ep)));
        };
        let (visible, excluded) = Self::visible(&stored.spec, &ep, settings);
        let Some((op, access)) = visible
            .iter()
            .find(|(o, _)| o.id == operation)
            .map(|(o, a)| ((*o).clone(), *a))
        else {
            return Err(match excluded.iter().find(|(o, _)| o.id == operation) {
                Some((o, why)) => Refused::Excluded(tools::not_available(&operation), why.clone(), o.label()),
                None => Refused::NotAvailable(tools::not_available(&operation)),
            });
        };
        let empty = Map::new();
        let params = arguments.get("params").and_then(Value::as_object).unwrap_or(&empty);
        let built = match request::build(&op, params, arguments.get("body").filter(|b| !b.is_null())) {
            Ok(b) => b,
            Err(CallError::Arguments(text)) => return Err(Refused::Error(text)),
            Err(CallError::Excluded(why)) => {
                return Err(Refused::Excluded(tools::not_available(&operation), why, op.label()));
            }
        };
        let team = TeamRules::parse(&ep.module.exclude, &ep.module.include).unwrap_or_default();
        if let Some(why) = request::excluded_by(&built, &op, &team.exclude, &excluded) {
            return Err(Refused::Excluded(tools::not_available(&operation), why, op.label()));
        }
        if !self.within_rate(&ep.key) {
            return Err(Refused::Error(format!(
                "{}: more than {RATE_PER_MINUTE} calls in a minute – wait a moment",
                ep.title()
            )));
        }
        Ok(Prepared {
            endpoint: ep,
            operation: op,
            access,
            built,
        })
    }

    fn within_rate(&self, key: &str) -> bool {
        let mut calls = locked(&self.calls);
        let list = calls.entry(key.to_owned()).or_default();
        let now = Instant::now();
        while list
            .front()
            .is_some_and(|t| now.duration_since(*t) > Duration::from_secs(60))
        {
            list.pop_front();
        }
        if list.len() >= RATE_PER_MINUTE {
            return false;
        }
        list.push_back(now);
        true
    }

    /// Sends a prepared request with the module's login; the answer text for the assistant.
    pub fn send(
        &self,
        app: &dyn TunnelInfo,
        secrets: &dyn SecretAccess,
        settings: &Settings,
        prepared: &Prepared,
    ) -> Result<String, ApiError> {
        let ep = &prepared.endpoint;
        let curl = curl()?;
        let base = BaseUrl::parse(&ep.module.base_url).map_err(ApiError::Failed)?;
        let (target, connect_to) = target(app, ep, &base)?;
        let built = &prepared.built;
        let device = device(settings, ep);
        let mut login = self.login(&curl, secrets, ep, &device, true)?;
        let mut query = built.query.clone();
        query.append(&mut login.query);
        let url = Built { query, ..built.clone() }.url(&target);
        let mut headers = built.headers.clone();
        headers.push(("Accept".into(), "application/json, */*;q=0.5".into()));
        let mut cookies = built.cookies.clone();
        cookies.append(&mut login.cookies);
        if !cookies.is_empty() {
            let text: Vec<String> = cookies.iter().map(|(k, v)| format!("{k}={v}")).collect();
            headers.push(("Cookie".into(), text.join("; ")));
        }
        let body = built.body.as_ref().map(|(content_type, text)| {
            headers.push(("Content-Type".into(), content_type.clone()));
            text.clone()
        });
        headers.append(&mut login.headers);
        let options = login.options;
        let request = Request {
            method: built.method.as_str(),
            url,
            headers,
            body,
            connect_to,
            options,
        };
        let response = remote::send(&curl, &request).map_err(ApiError::Failed)?;
        if response.status == 401 && needs_browser(ep.module.auth) {
            return Err(ApiError::NeedsLogin);
        }
        Ok(tools::answer_text(
            response.status,
            &response.headers,
            &response.body,
            MAX_ANSWER,
        ))
    }

    // MARK: logins

    /// The login parts of a request. `interactive`: a locked store may prompt (the user's or an assistant's action).
    fn login(
        &self,
        curl: &std::path::Path,
        secrets: &dyn SecretAccess,
        ep: &ApiEndpoint,
        device: &ApiModuleSettings,
        interactive: bool,
    ) -> Result<Login, ApiError> {
        let m = &ep.module;
        let mut login = Login::default();
        let saved = || -> Result<ApiSecret, ApiError> {
            match secrets.stored_secret(&ep.secret_account(), interactive) {
                StoredSecret::Found(s) => Ok(serde_json::from_str(s.expose()).unwrap_or_default()),
                StoredSecret::NotSaved => Ok(ApiSecret::default()),
                StoredSecret::Locked | StoredSecret::Unreadable => Err(ApiError::LoginLocked),
            }
        };
        let value = |s: &ApiSecret| -> Result<String, ApiError> {
            if s.secret.is_empty() {
                Err(ApiError::NeedsLogin)
            } else {
                Ok(s.secret.clone())
            }
        };
        let needs_saved = m.auth != ApiAuth::None && m.auth != ApiAuth::Negotiate || m.client_cert;
        let secret = if needs_saved { saved()? } else { ApiSecret::default() };
        match m.auth {
            ApiAuth::None => {}
            ApiAuth::ApiKey => {
                let name = m.key_name.clone().unwrap_or_default();
                let key = value(&secret)?;
                match m.key_in.unwrap_or_default() {
                    ApiKeyIn::Header => login.headers.push((name, key)),
                    ApiKeyIn::Query => login.query.push((name, key)),
                    ApiKeyIn::Cookie => login.cookies.push((name, key)),
                }
            }
            ApiAuth::Bearer => login
                .headers
                .push(("Authorization".into(), format!("Bearer {}", value(&secret)?))),
            ApiAuth::Basic | ApiAuth::Digest | ApiAuth::Ntlm => {
                let user = m.user.clone().unwrap_or_default();
                login
                    .options
                    .push(("user", Some(format!("{user}:{}", value(&secret)?))));
                login.options.push((
                    match m.auth {
                        ApiAuth::Digest => "digest",
                        ApiAuth::Ntlm => "ntlm",
                        _ => "basic",
                    },
                    None,
                ));
            }
            ApiAuth::Negotiate => {
                login.options.push(("negotiate", None));
                login.options.push(("user", Some(":".into())));
            }
            ApiAuth::AwsSigv4 => {
                if secret.id.is_empty() {
                    return Err(ApiError::NeedsLogin);
                }
                login.options.push((
                    "aws-sigv4",
                    Some(format!(
                        "aws:amz:{}:{}",
                        m.region.as_deref().unwrap_or_default(),
                        m.service.as_deref().unwrap_or_default()
                    )),
                ));
                login
                    .options
                    .push(("user", Some(format!("{}:{}", secret.id, value(&secret)?))));
            }
            ApiAuth::OauthClient => {
                let token = self.client_token(curl, ep, &value(&secret)?)?;
                login.headers.push(("Authorization".into(), format!("Bearer {token}")));
            }
            ApiAuth::OauthCode | ApiAuth::Oidc | ApiAuth::OauthDevice => {
                let tokens = secret.tokens.clone().ok_or(ApiError::NeedsLogin)?;
                let token = if tokens.expired(now()) {
                    let fresh = refresh(curl, &tokens, &secret.secret)?;
                    let mut saved_again = secret.clone();
                    saved_again.tokens = Some(fresh.clone());
                    save_secret(secrets, ep, &saved_again);
                    fresh.access_token
                } else {
                    tokens.access_token
                };
                login.headers.push(("Authorization".into(), format!("Bearer {token}")));
            }
        }
        if m.client_cert {
            if device.client_cert.is_empty() {
                return Err(ApiError::Failed(
                    "the client certificate is not chosen on this device (Settings → Connections → the API module)"
                        .into(),
                ));
            }
            login.options.push(("cert", Some(device.client_cert.clone())));
            if !device.client_key.is_empty() {
                login.options.push(("key", Some(device.client_key.clone())));
            }
            if !secret.cert_pass.is_empty() {
                login.options.push(("pass", Some(secret.cert_pass.clone())));
            }
        }
        if !device.ca_file.is_empty() {
            login.options.push(("cacert", Some(device.ca_file.clone())));
        }
        Ok(login)
    }

    /// OAuth 2 client credentials, kept in memory until a minute before it expires.
    fn client_token(&self, curl: &std::path::Path, ep: &ApiEndpoint, secret: &str) -> Result<String, ApiError> {
        if let Some((token, until)) = locked(&self.client_tokens).get(&ep.key)
            && Instant::now() < *until
        {
            return Ok(token.clone());
        }
        let m = &ep.module;
        let (token, seconds) = crate::monitor::oauth_token(
            curl,
            m.token_url.as_deref().unwrap_or_default(),
            m.client_id.as_deref().unwrap_or_default(),
            secret,
            &m.scopes.join(" "),
        )
        .map_err(|e| ApiError::Failed(format!("login: {e}")))?;
        let until = Instant::now() + Duration::from_secs(u64::try_from(seconds - 30).unwrap_or(0).max(1));
        locked(&self.client_tokens).insert(ep.key.clone(), (token.clone(), until));
        Ok(token)
    }

    /// The user changed or removed the login: forget cached tokens.
    pub fn forget(&self, ep: &ApiEndpoint) {
        locked(&self.client_tokens).remove(&ep.key);
    }

    /// Browser login with PKCE (`oauth-code`, `oidc` – the user's click or an approved request). The redirect goes to
    /// a loopback listener; the tokens are saved in the secret store.
    pub fn login_browser(
        &self,
        secrets: &dyn SecretAccess,
        ep: &ApiEndpoint,
        open_url: &dyn Fn(&str) -> Result<(), String>,
    ) -> Result<(), String> {
        let curl = curl().map_err(|e| e.text(ep))?;
        let m = &ep.module;
        let (authorize, token_url) = endpoints_of(&curl, m)?;
        let client_id = m.client_id.clone().unwrap_or_default();
        let mut saved = read_secret(secrets, ep).map_err(|e| e.text(ep))?;
        let listener = TcpListener::bind("127.0.0.1:0").map_err(|e| format!("No local port for the login: {e}"))?;
        let port = listener.local_addr().map_err(|e| e.to_string())?.port();
        let redirect = format!("http://127.0.0.1:{port}/callback");
        let random = |n| molecp_platform::ids::random_bytes(n).map_err(|e| format!("No random numbers: {e}"));
        let verifier = pure::base64url(&random(32)?);
        let state = pure::base64url(&random(16)?);
        let challenge = pure::pkce_challenge(&verifier);
        let scope = if m.scopes.is_empty() && m.auth == ApiAuth::Oidc {
            "openid".to_owned()
        } else {
            m.scopes.join(" ")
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
        let tokens = token_request(&curl, &token_url, &client_id, &pairs, None).map_err(|e| e.text(ep))?;
        saved.tokens = Some(tokens);
        save_secret(secrets, ep, &saved);
        Ok(())
    }

    /// Device code login (`oauth-device`): `show(user code, verification URL)` tells the user, then the token
    /// endpoint is polled until the user confirmed (≤ the code's lifetime, at most 15 minutes).
    pub fn login_device(
        &self,
        secrets: &dyn SecretAccess,
        ep: &ApiEndpoint,
        show: &dyn Fn(&str, &str),
    ) -> Result<(), String> {
        let curl = curl().map_err(|e| e.text(ep))?;
        let m = &ep.module;
        let client_id = m.client_id.clone().unwrap_or_default();
        let token_url = m.token_url.clone().unwrap_or_default();
        let scope = m.scopes.join(" ");
        let mut pairs = vec![("client_id", client_id.as_str())];
        if !scope.is_empty() {
            pairs.push(("scope", scope.as_str()));
        }
        let answer = post_form(&curl, m.device_url.as_deref().unwrap_or_default(), &pairs)
            .map_err(|e| e.text(ep))?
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
            std::thread::sleep(Duration::from_secs(interval));
            let pairs = [
                ("grant_type", "urn:ietf:params:oauth:grant-type:device_code"),
                ("device_code", device_code.as_str()),
                ("client_id", client_id.as_str()),
            ];
            let (status, answer) = post_form(&curl, &token_url, &pairs).map_err(|e| e.text(ep))?;
            match answer.get("error").and_then(Value::as_str) {
                Some("authorization_pending") => {}
                Some("slow_down") => interval = (interval + 5).min(60),
                Some(other) => return Err(format!("Login refused: {other}")),
                None if (200..300).contains(&status) => {
                    let tokens = Tokens::from_answer(&answer, now(), &client_id, &token_url, None)
                        .ok_or("The login server returned no token")?;
                    let mut saved = read_secret(secrets, ep).map_err(|e| e.text(ep))?;
                    saved.tokens = Some(tokens);
                    save_secret(secrets, ep, &saved);
                    return Ok(());
                }
                None => return Err(format!("The login server answered HTTP {status}")),
            }
        }
        Err("The login was not completed in time".into())
    }
}

fn not_loaded(ep: &ApiEndpoint) -> String {
    format!(
        "{}: the API description is not loaded – ask the user to load it in MoleCP (Settings → Connections → the API \
         module)",
        ep.id
    )
}

fn curl() -> Result<PathBuf, ApiError> {
    molecp_engine::config::Tools::curl()
        .ok_or_else(|| ApiError::Failed("curl is not installed (Settings → Requirements)".into()))
}

/// The base URL to call and curl's `connect-to` – through the tunnel http goes to 127.0.0.1:<port>, https keeps the
/// host name for TLS and only connects to the local port (like the remote MCP gateway).
fn target(app: &dyn TunnelInfo, ep: &ApiEndpoint, base: &BaseUrl) -> Result<(BaseUrl, Option<String>), ApiError> {
    let Some((server, index, key)) = &ep.tunnel else {
        return Ok((base.clone(), None));
    };
    if app.tunnel_state(key) != TunnelStatus::Connected {
        return Err(ApiError::TunnelDown);
    }
    let port = app.forward_port(server, *index).ok_or(ApiError::TunnelDown)?;
    if base.scheme == "http" {
        return Ok((
            BaseUrl {
                host: "127.0.0.1".into(),
                port: Some(port),
                ..base.clone()
            },
            None,
        ));
    }
    let connect = format!(
        "{}:{}:127.0.0.1:{port}",
        base.host,
        base.port.unwrap_or_else(|| base.default_port())
    );
    Ok((base.clone(), Some(connect)))
}

/// What the login adds to a request.
#[derive(Debug, Default)]
struct Login {
    headers: Vec<(String, String)>,
    query: Vec<(String, String)>,
    cookies: Vec<(String, String)>,
    options: Vec<(&'static str, Option<String>)>,
}

impl Login {
    fn apply(mut self, request: &mut Request) {
        request.headers.append(&mut self.headers);
        if !self.cookies.is_empty() {
            let text: Vec<String> = self.cookies.iter().map(|(k, v)| format!("{k}={v}")).collect();
            request.headers.push(("Cookie".into(), text.join("; ")));
        }
        if !self.query.is_empty() {
            let pairs: Vec<String> = self
                .query
                .iter()
                .map(|(k, v)| format!("{}={}", request::encode(k), request::encode(v)))
                .collect();
            let join = if request.url.contains('?') { '&' } else { '?' };
            request.url = format!("{}{join}{}", request.url, pairs.join("&"));
        }
        request.options.append(&mut self.options);
    }
}

fn read_secret(secrets: &dyn SecretAccess, ep: &ApiEndpoint) -> Result<ApiSecret, ApiError> {
    match secrets.stored_secret(&ep.secret_account(), true) {
        StoredSecret::Found(s) => Ok(serde_json::from_str(s.expose()).unwrap_or_default()),
        StoredSecret::NotSaved => Ok(ApiSecret::default()),
        StoredSecret::Locked | StoredSecret::Unreadable => Err(ApiError::LoginLocked),
    }
}

fn save_secret(secrets: &dyn SecretAccess, ep: &ApiEndpoint, value: &ApiSecret) {
    if value == &ApiSecret::default() {
        secrets.delete(&ep.secret_account());
    } else if let Ok(text) = serde_json::to_string(value) {
        secrets.save(&ep.secret_account(), &Secret::new(text));
    }
}

/// Saves the login values the user entered (Settings → Connections). Empty fields keep the saved value; browser
/// tokens stay unless `clear` (then everything goes).
pub fn save_login(
    secrets: &dyn SecretAccess,
    ep: &ApiEndpoint,
    secret: Option<&str>,
    id: Option<&str>,
    cert_pass: Option<&str>,
    clear: bool,
) -> Result<(), String> {
    if clear {
        secrets.delete(&ep.secret_account());
        return Ok(());
    }
    let mut saved = read_secret(secrets, ep).map_err(|e| e.text(ep))?;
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
    save_secret(secrets, ep, &saved);
    Ok(())
}

/// Which login values are saved (names only – never values): `(secret, id, certificate passphrase, browser login)`.
pub fn login_state(secrets: &dyn SecretAccess, ep: &ApiEndpoint) -> Option<(bool, bool, bool, bool)> {
    match secrets.stored_secret(&ep.secret_account(), false) {
        StoredSecret::Found(s) => {
            let v: ApiSecret = serde_json::from_str(s.expose()).unwrap_or_default();
            Some((
                !v.secret.is_empty(),
                !v.id.is_empty(),
                !v.cert_pass.is_empty(),
                v.tokens.is_some(),
            ))
        }
        StoredSecret::NotSaved => Some((false, false, false, false)),
        StoredSecret::Locked | StoredSecret::Unreadable => None,
    }
}

/// The authorization and token endpoints: from the module, or from the OIDC / OAuth discovery document.
fn endpoints_of(curl: &std::path::Path, m: &ApiModule) -> Result<(String, String), String> {
    if let (Some(a), Some(t)) = (&m.authorization_url, &m.token_url) {
        return Ok((a.clone(), t.clone()));
    }
    let discovery = m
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

fn post_form(curl: &std::path::Path, url: &str, pairs: &[(&str, &str)]) -> Result<(u16, Value), ApiError> {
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
        },
    )
    .map_err(|e| ApiError::Failed(format!("login: {e}")))?;
    Ok((
        response.status,
        serde_json::from_str(&response.body).unwrap_or(Value::Null),
    ))
}

fn token_request(
    curl: &std::path::Path,
    token_url: &str,
    client_id: &str,
    pairs: &[(&str, &str)],
    previous: Option<&str>,
) -> Result<Tokens, ApiError> {
    let (status, answer) = post_form(curl, token_url, pairs)?;
    if !(200..300).contains(&status) {
        return Err(ApiError::NeedsLogin);
    }
    Tokens::from_answer(&answer, now(), client_id, token_url, previous).ok_or(ApiError::NeedsLogin)
}

fn refresh(curl: &std::path::Path, tokens: &Tokens, client_secret: &str) -> Result<Tokens, ApiError> {
    let refresh = tokens.refresh_token.clone().ok_or(ApiError::NeedsLogin)?;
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

/// The neutral answer as JSON for the control socket.
pub fn refused_answer(refused: &Refused) -> Value {
    match refused {
        Refused::NotAvailable(text) | Refused::Excluded(text, ..) | Refused::Error(text) => {
            json!({"ok": true, "text": text, "isError": true})
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn spec_file_names_stay_inside_the_folder() {
        let apis = Apis::new(PathBuf::from("/c"));
        assert_eq!(apis.spec_path("A1/../../x"), PathBuf::from("/c/api-A1@..@..@x.json"));
        assert!(apis.spec_path("A1/billing").starts_with("/c"));
    }

    #[test]
    fn rate_limit_per_module() {
        let apis = Apis::new(PathBuf::from("/c"));
        for _ in 0..RATE_PER_MINUTE {
            assert!(apis.within_rate("a"));
        }
        assert!(!apis.within_rate("a"));
        assert!(apis.within_rate("b"), "another module has its own budget");
    }

    #[test]
    fn login_cookie_and_query_parts() {
        let mut r = Request {
            method: "GET",
            url: "https://x/a?b=1".into(),
            ..Request::default()
        };
        Login {
            query: vec![("appid".into(), "k y".into())],
            cookies: vec![("s".into(), "v".into())],
            ..Login::default()
        }
        .apply(&mut r);
        assert_eq!(r.url, "https://x/a?b=1&appid=k%20y");
        assert!(r.headers.contains(&("Cookie".into(), "s=v".into())));
    }
}
