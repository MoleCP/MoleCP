//! API modules (ADR 0060): the stored description (`catalog/api-<connection id>@<module>.json`, loaded from a URL or
//! uploaded – refreshed only on the user's click), the device review, the login of each kind and the requests over
//! the system `curl` (config on stdin, ADR 0034 – secrets never in argv). The rules (descriptions, request building,
//! exclusions, answer texts) are pure in `molecp-api`; the approvals and the tunnel live in the control socket.
//!
//! Order of an `api_call`: API and operation visible → request built from declared parameters only → last check of
//! the **built** request against every exclusion (`molecp_api::request::excluded_by`) → rate limit → (control:
//! write approval, tunnel) → login added → curl. An excluded operation gets the same answer as an unknown one.

use std::collections::{BTreeMap, HashMap, VecDeque};
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use molecp_api::fields::Fields;
use molecp_api::request::{self, BaseUrl, Built, CallError};
use molecp_api::rules::{self as api_rules, Access, OpState, Reviewed, TeamRules};
use molecp_api::spec::{self as api_spec, ApiSpec, Operation};
use molecp_api::tools;
use molecp_catalog::remote as pure;
use molecp_core::connections::{ApiModule, ModuleKind};
use molecp_core::models::{AiAccess, ForwardKind};
use molecp_engine::servers::Catalog;
use molecp_engine::settings::{ApiModuleSettings, Settings, ToolReview};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

use crate::access::{SecretAccess, TunnelInfo, TunnelStatus};
use crate::http_login::{self, LoginError, LoginTest, Logins, TestOutcome};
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

impl From<LoginError> for ApiError {
    fn from(e: LoginError) -> Self {
        match e {
            LoginError::NeedsLogin => Self::NeedsLogin,
            LoginError::Locked => Self::LoginLocked,
            LoginError::Failed(text) => Self::Failed(text),
        }
    }
}

impl ApiError {
    pub fn text(&self, ep: &ApiEndpoint) -> String {
        match self {
            Self::NeedsLogin if ep.module.login.auth.needs_browser() => format!(
                "{}: not logged in – ask the user to log in in MoleCP (Connections → the API module)",
                ep.title()
            ),
            Self::NeedsLogin => format!(
                "{}: the login value is not saved – ask the user to enter it in MoleCP (Connections → the \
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
    /// Fields the data rules took out of the answer (ADR 0083) – for the activity log.
    pub removed: Arc<AtomicUsize>,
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
    /// The logins (client credentials tokens in memory) – shared with the MCP gateway.
    pub logins: Arc<Logins>,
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
            logins: Arc::new(Logins::default()),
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

    /// The stored description's file – its time and size tell the sidebar's review count when to count again.
    pub fn spec_file(&self, ep: &ApiEndpoint) -> PathBuf {
        self.spec_path(&ep.key)
    }

    /// The stored description of a module that moved to another connection (merged, ADR 0086) – one uploaded as a file
    /// cannot be loaded again. A description the target has already stays.
    pub fn copy_spec(&self, from: &str, to: &str) {
        let (from, to) = (self.spec_path(from), self.spec_path(to));
        if to.exists() {
            return;
        }
        if let Ok(text) = std::fs::read(&from) {
            let _ = molecp_platform::fs::write_private(&to, &text);
        }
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
            files: Vec::new(),
        };
        if own {
            let device = device(&app.settings(), ep);
            let login = self
                .logins
                .parts(
                    &curl,
                    secrets,
                    &ep.secret_account(),
                    &ep.module.login,
                    &device.tls,
                    true,
                )
                .map_err(|e| ApiError::from(e).text(ep))?;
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
                    return match Fields::parse(&ep.module.exclude_fields) {
                        Ok(fields) => text(tools::describe_text(&ep.id, &stored.spec, op, *access, &fields), false),
                        Err(e) => text(e, true),
                    };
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
        // a parameter, filter or sort on a hidden field would reveal its values (ADR 0083)
        let fields = Fields::parse(&ep.module.exclude_fields).map_err(Refused::Error)?;
        if let Some(field) = fields.in_request(params, arguments.get("body")) {
            return Err(Refused::Excluded(
                format!("Refused: {field} is not available."),
                format!("field rule for {field}"),
                op.label(),
            ));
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
            removed: Arc::default(),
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
        let mut login = self.logins.parts(
            &curl,
            secrets,
            &ep.secret_account(),
            &ep.module.login,
            &device.tls,
            true,
        )?;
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
            files: login.files,
        };
        let response = remote::send(&curl, &request).map_err(ApiError::Failed)?;
        if response.status == 401 && ep.module.login.auth.needs_browser() {
            return Err(ApiError::NeedsLogin);
        }
        let (body, removed) = Fields::parse(&ep.module.exclude_fields)
            .and_then(|f| f.strip(&response.body))
            .map_err(|e| ApiError::Failed(format!("HTTP {} – {e}", response.status)))?;
        prepared.removed.store(removed, Ordering::Relaxed);
        let mut text = tools::answer_text(response.status, &response.headers, &body, MAX_ANSWER);
        if removed > 0 {
            text.push_str(tools::FIELDS_NOTE);
            text.push('\n');
        }
        Ok(text)
    }

    /// "Test Login" (the user's click): one `GET` with the login – the description when it lies on the API, else the
    /// base URL. 401 / 403 = refused; any other answer shows that the login got through.
    pub fn test_login(&self, app: &dyn TunnelInfo, secrets: &dyn SecretAccess, ep: &ApiEndpoint) -> LoginTest {
        let failed = |text: String| LoginTest::new(TestOutcome::Failed, text);
        let curl = match http_login::curl() {
            Ok(c) => c,
            Err(e) => return failed(e),
        };
        let base = match BaseUrl::parse(&ep.module.base_url) {
            Ok(b) => b,
            Err(e) => return failed(e),
        };
        let (target, connect_to) = match target(app, ep, &base) {
            Ok(t) => t,
            Err(e) => return failed(e.text(ep)),
        };
        let device = device(&app.settings(), ep);
        self.logins.forget(&ep.secret_account());
        let parts = match self.logins.parts(
            &curl,
            secrets,
            &ep.secret_account(),
            &ep.module.login,
            &device.tls,
            true,
        ) {
            Ok(p) => p,
            Err(e) => return LoginTest::missing(&ep.module.login, &e),
        };
        let path = match ep.module.spec.as_deref() {
            Some(spec) if spec.starts_with('/') => spec.to_owned(),
            _ if target.prefix.is_empty() => "/".to_owned(),
            _ => target.prefix.clone(),
        };
        let mut request = Request {
            method: "GET",
            url: format!("{}{path}", target.origin()),
            headers: vec![("Accept".into(), "application/json, */*;q=0.5".into())],
            body: None,
            connect_to,
            options: Vec::new(),
            files: Vec::new(),
        };
        parts.apply(&mut request);
        match remote::send(&curl, &request) {
            Ok(response) => LoginTest::of_status(response.status, &format!("GET {path}")),
            Err(e) => failed(format!("Not reached: {e}")),
        }
    }

    /// The user changed or removed the login: forget cached tokens.
    pub fn forget(&self, ep: &ApiEndpoint) {
        self.logins.forget(&ep.secret_account());
    }

    /// Browser login with PKCE (`oauth-code`, `oidc`) – see [`Logins::login_browser`].
    pub fn login_browser(
        &self,
        secrets: &dyn SecretAccess,
        ep: &ApiEndpoint,
        open_url: &dyn Fn(&str) -> Result<(), String>,
    ) -> Result<(), String> {
        self.logins
            .login_browser(secrets, &ep.secret_account(), &ep.module.login, open_url)
    }

    /// Device code login (`oauth-device`) – see [`Logins::login_device`].
    pub fn login_device(
        &self,
        secrets: &dyn SecretAccess,
        ep: &ApiEndpoint,
        show: &dyn Fn(&str, &str),
    ) -> Result<(), String> {
        self.logins
            .login_device(secrets, &ep.secret_account(), &ep.module.login, show)
    }
}

fn not_loaded(ep: &ApiEndpoint) -> String {
    format!(
        "{}: the API description is not loaded – ask the user to load it in MoleCP (Connections → the API \
         module)",
        ep.id
    )
}

fn curl() -> Result<PathBuf, ApiError> {
    http_login::curl().map_err(ApiError::Failed)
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
}
