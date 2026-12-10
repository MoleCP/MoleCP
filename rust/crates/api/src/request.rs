//! Building one API request from an AI assistant's arguments (ADR 0060) – and refusing it when it must not leave
//! the app. Everything the assistant sends is untrusted: only parameters the operation declares, path values that
//! cannot change the path, no headers that carry logins or rewrite the request (method overrides, forwarding), a
//! target that is always the module's `base-url`.
//!
//! The last step, `excluded_by`, looks at the **built** request (method + decoded path), not at the operation the
//! assistant named: a parameter that lands on an excluded route, or a path that no longer fits its own template, is
//! refused too (user, 2026-12-10: "excluded should really be excluded").

use std::fmt::Write as _;

use serde_json::{Map, Value};

use crate::rules::{Rule, fits_template};
use crate::spec::{Method, Operation, ParamIn};

/// Largest request body sent (bytes).
pub const MAX_BODY: usize = 1024 * 1024;

/// Headers an assistant may never set, whatever the description declares: logins (MoleCP adds them), routing and
/// method overrides (would turn an allowed GET into a DELETE on the server).
const DENIED_HEADERS: [&str; 16] = [
    "authorization",
    "proxy-authorization",
    "cookie",
    "set-cookie",
    "host",
    "content-length",
    "transfer-encoding",
    "connection",
    "upgrade",
    "te",
    "forwarded",
    "x-real-ip",
    "x-http-method-override",
    "x-http-method",
    "x-method-override",
    "x-original-url",
];

/// Query / form fields that override the method on many frameworks (Rails, Laravel, Symfony).
const METHOD_OVERRIDE_FIELDS: [&str; 3] = ["_method", "x-http-method-override", "_http_method"];

fn header_denied(name: &str) -> bool {
    let n = name.to_ascii_lowercase();
    DENIED_HEADERS.contains(&n.as_str()) || n.starts_with("x-forwarded-") || n.starts_with("proxy-")
}

/// The module's `base-url`, checked.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BaseUrl {
    pub scheme: String,
    pub host: String,
    pub port: Option<u16>,
    /// Path prefix without trailing `/` (`/v2`, or empty).
    pub prefix: String,
}

impl BaseUrl {
    /// http(s) only, no user info, query or fragment; host = DNS name, IPv4 or `[IPv6]`.
    pub fn parse(url: &str) -> Result<Self, String> {
        let bad = |why: &str| format!("Invalid base URL `{url}`: {why}");
        if url.chars().any(|c| c.is_control() || c.is_whitespace()) {
            return Err(bad("spaces or control characters"));
        }
        let (scheme, rest) = url
            .split_once("://")
            .ok_or_else(|| bad("missing http:// or https://"))?;
        let scheme = scheme.to_ascii_lowercase();
        if scheme != "http" && scheme != "https" {
            return Err(bad("only http and https"));
        }
        if rest.contains('?') || rest.contains('#') {
            return Err(bad("no query or fragment"));
        }
        let (authority, path) = match rest.find('/') {
            Some(i) => (&rest[..i], &rest[i..]),
            None => (rest, ""),
        };
        if authority.contains('@') {
            return Err(bad("no user name or password in the URL"));
        }
        let (host, port) = if let Some(v6) = authority.strip_prefix('[') {
            let (h, after) = v6.split_once(']').ok_or_else(|| bad("broken IPv6 address"))?;
            (format!("[{h}]"), after.strip_prefix(':'))
        } else {
            match authority.rsplit_once(':') {
                Some((h, p)) => (h.to_owned(), Some(p)),
                None => (authority.to_owned(), None),
            }
        };
        let host_ok = !host.is_empty()
            && host.len() <= 253
            && (host.starts_with('[') || host.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '.'))
            && !host.starts_with('-');
        if !host_ok {
            return Err(bad("invalid host"));
        }
        let port = match port {
            Some(p) => Some(
                p.parse::<u16>()
                    .ok()
                    .filter(|p| *p > 0)
                    .ok_or_else(|| bad("invalid port"))?,
            ),
            None => None,
        };
        if path.split('/').any(|s| s == "." || s == "..") || path.contains('\\') {
            return Err(bad("invalid path"));
        }
        Ok(Self {
            scheme,
            host: host.to_ascii_lowercase(),
            port,
            prefix: path.trim_end_matches('/').to_owned(),
        })
    }

    pub fn default_port(&self) -> u16 {
        self.port.unwrap_or(if self.scheme == "https" { 443 } else { 80 })
    }

    /// `localhost`, `127.x`, `[::1]`.
    pub fn is_loopback(&self) -> bool {
        self.host == "localhost" || self.host.starts_with("127.") || self.host == "[::1]"
    }

    /// `scheme://host[:port]`
    pub fn origin(&self) -> String {
        match self.port {
            Some(p) => format!("{}://{}:{p}", self.scheme, self.host),
            None => format!("{}://{}", self.scheme, self.host),
        }
    }
}

/// Percent-encodes everything but RFC 3986 unreserved characters.
pub fn encode(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for b in value.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'.' | b'_' | b'~') {
            out.push(b as char);
        } else {
            let _ = write!(out, "%{b:02X}");
        }
    }
    out
}

/// Decodes `%XX` once (invalid sequences stay as they are).
pub fn decode(value: &str) -> String {
    let bytes = value.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            let hex = std::str::from_utf8(&bytes[i + 1..i + 3]).ok();
            if let Some(b) = hex.and_then(|h| u8::from_str_radix(h, 16).ok()) {
                out.push(b);
                i += 3;
                continue;
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// A built request – what curl gets (plus the login MoleCP adds).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Built {
    pub method: Method,
    /// Encoded path below the base URL's prefix (`/invoices/42`).
    pub path: String,
    pub query: Vec<(String, String)>,
    pub headers: Vec<(String, String)>,
    pub cookies: Vec<(String, String)>,
    /// (content type, body text)
    pub body: Option<(String, String)>,
}

impl Built {
    /// The full URL below `base`.
    pub fn url(&self, base: &BaseUrl) -> String {
        let mut url = format!("{}{}{}", base.origin(), base.prefix, self.path);
        if !self.query.is_empty() {
            url.push('?');
            let pairs: Vec<String> = self
                .query
                .iter()
                .map(|(k, v)| format!("{}={}", encode(k), encode(v)))
                .collect();
            url.push_str(&pairs.join("&"));
        }
        url
    }

    /// The decoded path segments the server will see (`%2F` is a `/` for many servers).
    pub fn segments(&self) -> Vec<String> {
        decode(&self.path)
            .split('/')
            .filter(|s| !s.is_empty())
            .map(str::to_owned)
            .collect()
    }
}

/// Why a call is refused.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CallError {
    /// The assistant's arguments are wrong (the text tells it what to fix).
    Arguments(String),
    /// The built request lands on an excluded route; the text is the rule / reason (for the activity log only –
    /// the assistant gets the "not available" answer).
    Excluded(String),
}

fn scalar_text(name: &str, v: &Value) -> Result<String, CallError> {
    match v {
        Value::String(s) => Ok(s.clone()),
        Value::Number(n) => Ok(n.to_string()),
        Value::Bool(b) => Ok(b.to_string()),
        _ => Err(CallError::Arguments(format!(
            "Parameter `{name}` must be a string, number or boolean"
        ))),
    }
}

/// A path value must stay one segment, also after the server decodes it once or twice.
fn check_path_value(name: &str, value: &str) -> Result<(), CallError> {
    let bad = || {
        CallError::Arguments(format!(
            "Parameter `{name}` contains characters that would change the path"
        ))
    };
    let lower = value.to_ascii_lowercase();
    if value.is_empty()
        || value == "."
        || value == ".."
        || value
            .chars()
            .any(|c| c.is_control() || matches!(c, '/' | '\\' | '?' | '#' | ';'))
        || ["%2f", "%5c", "%2e", "%00", "%3b", "%3f", "%23", "%25"]
            .iter()
            .any(|s| lower.contains(s))
    {
        return Err(bad());
    }
    Ok(())
}

fn check_value_text(name: &str, value: &str) -> Result<(), CallError> {
    if value.chars().any(|c| c.is_control() && c != '\t') {
        return Err(CallError::Arguments(format!(
            "Parameter `{name}` contains control characters"
        )));
    }
    Ok(())
}

/// Builds the request for `op` from `params` (by parameter name) and `body`.
pub fn build(op: &Operation, params: &Map<String, Value>, body: Option<&Value>) -> Result<Built, CallError> {
    for name in params.keys() {
        if !op.parameters.iter().any(|p| &p.name == name) {
            let known: Vec<&str> = op.parameters.iter().map(|p| p.name.as_str()).collect();
            return Err(CallError::Arguments(format!(
                "Unknown parameter `{name}` – this operation takes: {}",
                if known.is_empty() {
                    "none".into()
                } else {
                    known.join(", ")
                }
            )));
        }
    }
    let mut path = String::new();
    let mut query = Vec::new();
    let mut headers = Vec::new();
    let mut cookies = Vec::new();
    for seg in op.path.split('/').filter(|s| !s.is_empty()) {
        path.push('/');
        match seg.strip_prefix('{').and_then(|s| s.strip_suffix('}')) {
            Some(name) => {
                let v = params
                    .get(name)
                    .ok_or_else(|| CallError::Arguments(format!("Missing path parameter `{name}`")))?;
                let text = scalar_text(name, v)?;
                check_path_value(name, &text)?;
                path.push_str(&encode(&text));
            }
            None => path.push_str(seg),
        }
    }
    if path.is_empty() {
        path.push('/');
    }
    for p in &op.parameters {
        let Some(v) = params.get(&p.name) else {
            if p.required && p.location != ParamIn::Path {
                return Err(CallError::Arguments(format!("Missing required parameter `{}`", p.name)));
            }
            continue;
        };
        match p.location {
            ParamIn::Path => {}
            ParamIn::Query => {
                if METHOD_OVERRIDE_FIELDS.contains(&p.name.to_ascii_lowercase().as_str()) {
                    return Err(CallError::Arguments(format!("Parameter `{}` is not allowed", p.name)));
                }
                let values: Vec<&Value> = match v {
                    Value::Array(items) => items.iter().collect(),
                    other => vec![other],
                };
                for item in values {
                    let t = scalar_text(&p.name, item)?;
                    check_value_text(&p.name, &t)?;
                    query.push((p.name.clone(), t));
                }
            }
            ParamIn::Header => {
                if header_denied(&p.name) || !p.name.chars().all(|c| c.is_ascii_alphanumeric() || c == '-') {
                    return Err(CallError::Arguments(format!("Header `{}` cannot be set", p.name)));
                }
                let t = scalar_text(&p.name, v)?;
                check_value_text(&p.name, &t)?;
                headers.push((p.name.clone(), t));
            }
            ParamIn::Cookie => {
                let t = scalar_text(&p.name, v)?;
                if t.chars().any(|c| c.is_control() || matches!(c, ';' | ',')) {
                    return Err(CallError::Arguments(format!(
                        "Cookie `{}` contains invalid characters",
                        p.name
                    )));
                }
                cookies.push((p.name.clone(), t));
            }
        }
    }
    let body = match (body, &op.body) {
        (None | Some(Value::Null), Some(b)) if b.required => {
            return Err(CallError::Arguments("This operation needs a request body".into()));
        }
        (None | Some(Value::Null), _) => None,
        (Some(_), None) => return Err(CallError::Arguments("This operation takes no request body".into())),
        (Some(v), Some(b)) if b.is_form() => {
            let Value::Object(fields) = v else {
                return Err(CallError::Arguments("The body must be an object of form fields".into()));
            };
            let mut pairs = Vec::new();
            for (k, v) in fields {
                if METHOD_OVERRIDE_FIELDS.contains(&k.to_ascii_lowercase().as_str()) {
                    return Err(CallError::Arguments(format!("Form field `{k}` is not allowed")));
                }
                pairs.push(format!("{}={}", encode(k), encode(&scalar_text(k, v)?)));
            }
            Some((b.content_type.clone(), pairs.join("&")))
        }
        (Some(v), Some(b)) => {
            if let Value::Object(fields) = v
                && fields
                    .keys()
                    .any(|k| METHOD_OVERRIDE_FIELDS.contains(&k.to_ascii_lowercase().as_str()))
            {
                return Err(CallError::Arguments("Field `_method` is not allowed".into()));
            }
            let ct = if b.content_type.to_ascii_lowercase().contains("json") {
                b.content_type.clone()
            } else {
                "application/json".to_owned()
            };
            Some((ct, v.to_string()))
        }
    };
    if body.as_ref().is_some_and(|(_, t)| t.len() > MAX_BODY) {
        return Err(CallError::Arguments(format!(
            "The body is larger than {} KB",
            MAX_BODY / 1024
        )));
    }
    Ok(Built {
        method: op.method,
        path,
        query,
        headers,
        cookies,
        body,
    })
}

/// The last check before a request leaves the app: the built request (method + decoded path) against every
/// exclusion. `excluded_ops` = the operations excluded for any reason with that reason. Returns the reason when the
/// request must be refused.
pub fn excluded_by(
    built: &Built,
    own: &Operation,
    rules: &[Rule],
    excluded_ops: &[(&Operation, String)],
) -> Option<String> {
    let segments = built.segments();
    if segments
        .iter()
        .any(|s| s == "." || s == ".." || s.contains('/') || s.contains('\\'))
    {
        return Some("path traversal".into());
    }
    if !fits_template(own, &segments) {
        return Some("parameters change the path".into());
    }
    if built.headers.iter().any(|(n, _)| header_denied(n))
        || built
            .query
            .iter()
            .any(|(k, _)| METHOD_OVERRIDE_FIELDS.contains(&k.to_ascii_lowercase().as_str()))
    {
        return Some("method override".into());
    }
    if let Some(r) = rules
        .iter()
        .find(|r| r.matches_request(built.method.as_str(), &segments))
    {
        return Some(format!("team rule {}", r.text()));
    }
    excluded_ops
        .iter()
        .find(|(op, _)| op.method == built.method && fits_template(op, &segments))
        .map(|(_, why)| why.clone())
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;
    use crate::rules::TeamRules;
    use crate::spec::parse;
    use serde_json::json;

    #[allow(clippy::needless_pass_by_value)]
    fn params(v: Value) -> Map<String, Value> {
        v.as_object().cloned().unwrap()
    }

    #[test]
    fn base_urls() {
        let b = BaseUrl::parse("https://api.example.com/v2/").unwrap();
        assert_eq!(b.prefix, "/v2");
        assert_eq!(b.origin(), "https://api.example.com");
        assert!(BaseUrl::parse("http://127.0.0.1:8080").unwrap().is_loopback());
        for bad in [
            "ftp://x.example.com",
            "https://user:pw@x.example.com",
            "https://x.example.com/?a=1",
            "https://x.example.com/a/../b",
            "https://-x.example.com",
            "https://x.example.com:99999",
            "https://x example.com",
        ] {
            assert!(BaseUrl::parse(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn builds_requests() {
        let spec = parse(crate::spec::tests::SHOP).unwrap();
        let list = spec.operation("listInvoices").unwrap();
        let r = build(list, &params(json!({"status": "open"})), None).unwrap();
        let base = BaseUrl::parse("https://api.example.com/v2").unwrap();
        assert_eq!(r.url(&base), "https://api.example.com/v2/invoices?status=open");
        let get = spec.operation("getInvoice").unwrap();
        let r = build(get, &params(json!({"id": "A 1"})), None).unwrap();
        assert_eq!(r.path, "/invoices/A%201");
        assert!(build(list, &params(json!({"nope": 1})), None).is_err());
        assert!(build(get, &params(json!({})), None).is_err());
        let create = spec.operation("createInvoice").unwrap();
        assert!(build(create, &params(json!({})), None).is_err());
        assert!(build(create, &params(json!({})), Some(&json!({"id": "x"}))).is_ok());
        assert!(build(create, &params(json!({})), Some(&json!({"_method": "DELETE"}))).is_err());
    }

    #[test]
    fn path_tricks_are_refused() {
        let spec = parse(crate::spec::tests::SHOP).unwrap();
        let get = spec.operation("getInvoice").unwrap();
        for v in [
            "42/../admin",
            "42%2Fx",
            "..",
            ".",
            "a\\b",
            "a;b",
            "42%252F",
            "a?b",
            "%2e%2e",
            "",
        ] {
            assert!(build(get, &params(json!({"id": v})), None).is_err(), "{v}");
        }
    }

    #[test]
    fn excluded_routes_are_refused_on_the_built_request() {
        let spec = parse(crate::spec::tests::SHOP).unwrap();
        let team = TeamRules::parse(&["DELETE /**".into(), "GET /invoices/secret".into()], &[]).unwrap();
        let get = spec.operation("getInvoice").unwrap();
        let excluded: Vec<(&Operation, String)> = spec
            .operations
            .iter()
            .filter_map(|o| team.excludes(o).map(|r| (o, r)))
            .collect();
        // a value that names an excluded literal route
        let r = build(get, &params(json!({"id": "secret"})), None).unwrap();
        assert!(excluded_by(&r, get, &team.exclude, &excluded).is_some());
        let ok = build(get, &params(json!({"id": "42"})), None).unwrap();
        assert!(excluded_by(&ok, get, &team.exclude, &excluded).is_none());
        // a request that no longer fits its own template (should be impossible after build – defense in depth)
        let mut forged = ok.clone();
        forged.path = "/invoices/42%2Fpay".into();
        assert!(excluded_by(&forged, get, &team.exclude, &excluded).is_some());
        // an excluded operation's template (by id rule) covers the same method + path
        let by_id = TeamRules::parse(&["getInvoice".into()], &[]).unwrap();
        let ex: Vec<(&Operation, String)> = spec
            .operations
            .iter()
            .filter_map(|o| by_id.excludes(o).map(|r| (o, r)))
            .collect();
        assert!(excluded_by(&ok, get, &by_id.exclude, &ex).is_some());
    }

    #[test]
    fn decode_once() {
        assert_eq!(decode("a%2Fb%2"), "a/b%2");
        assert_eq!(decode("%41%zz"), "A%zz");
    }
}
