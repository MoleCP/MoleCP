//! Pure parts of the remote MCP gateway (ADR 0034): HTTP responses as `curl -D -` prints them, server-sent events,
//! JSON-RPC requests, OAuth helpers (PKCE S256, URL / form encoding, metadata URLs, `WWW-Authenticate`) and the tool
//! review (which remote tools are offered to AI assistants). No I/O – `molecp-data::remote` runs curl.

use std::collections::BTreeMap;
use std::fmt::Write as _;

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

/// MCP protocol version the gateway speaks (streamable HTTP).
pub const PROTOCOL_VERSION: &str = "2025-06-18";

// MARK: HTTP

/// One HTTP response: status, headers (names lower case), body.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct HttpResponse {
    pub status: u16,
    pub headers: Vec<(String, String)>,
    pub body: String,
}

impl HttpResponse {
    pub fn header(&self, name: &str) -> Option<&str> {
        let name = name.to_ascii_lowercase();
        self.headers.iter().find(|(n, _)| *n == name).map(|(_, v)| v.as_str())
    }

    pub fn is_success(&self) -> bool {
        (200..300).contains(&self.status)
    }
}

/// Parses `curl -sS -D - …` output: one or more header blocks (`HTTP/1.1 100 Continue`, redirects are not followed),
/// a blank line, then the body. The last header block is the response.
pub fn parse_http(raw: &str) -> Option<HttpResponse> {
    let mut rest = raw;
    let mut response = None;
    while rest.starts_with("HTTP/") {
        let end = rest
            .find("\r\n\r\n")
            .map(|i| (i, 4))
            .or_else(|| rest.find("\n\n").map(|i| (i, 2)))?;
        let (head, tail) = rest.split_at(end.0);
        rest = &tail[end.1..];
        let mut lines = head.lines();
        let status_line = lines.next()?;
        let status: u16 = status_line.split_whitespace().nth(1)?.parse().ok()?;
        let headers = lines
            .filter_map(|l| l.split_once(':'))
            .map(|(n, v)| (n.trim().to_ascii_lowercase(), v.trim().to_owned()))
            .collect();
        response = Some(HttpResponse {
            status,
            headers,
            body: String::new(),
        });
    }
    let mut response = response?;
    rest.clone_into(&mut response.body);
    Some(response)
}

/// `data:` payloads of a server-sent event stream (one per event; multi-line data joined with `\n`).
pub fn sse_data(body: &str) -> Vec<String> {
    let mut events = Vec::new();
    let mut current: Vec<&str> = Vec::new();
    for line in body.lines() {
        let line = line.strip_suffix('\r').unwrap_or(line);
        if line.is_empty() {
            if !current.is_empty() {
                events.push(current.join("\n"));
                current.clear();
            }
        } else if let Some(data) = line.strip_prefix("data:") {
            current.push(data.strip_prefix(' ').unwrap_or(data));
        }
    }
    if !current.is_empty() {
        events.push(current.join("\n"));
    }
    events
}

/// The JSON-RPC answer with `id` in a response body – plain JSON or an SSE stream (notifications are skipped).
pub fn rpc_result(response: &HttpResponse, id: i64) -> Result<Value, String> {
    let is_sse = response
        .header("content-type")
        .is_some_and(|c| c.to_ascii_lowercase().starts_with("text/event-stream"));
    let messages: Vec<Value> = if is_sse {
        sse_data(&response.body)
            .iter()
            .filter_map(|d| serde_json::from_str(d).ok())
            .collect()
    } else {
        match serde_json::from_str::<Value>(&response.body) {
            Ok(Value::Array(list)) => list,
            Ok(v) => vec![v],
            Err(e) => return Err(format!("The MCP server sent no JSON ({e})")),
        }
    };
    let message = messages
        .into_iter()
        .find(|m| m.get("id").and_then(Value::as_i64) == Some(id))
        .ok_or("The MCP server sent no answer to the request")?;
    if let Some(error) = message.get("error") {
        let text = error.get("message").and_then(Value::as_str).unwrap_or("unknown error");
        return Err(format!("MCP error: {text}"));
    }
    message
        .get("result")
        .cloned()
        .ok_or_else(|| "The MCP answer has no result".to_owned())
}

/// A JSON-RPC request.
pub fn rpc(id: i64, method: &str, params: &Value) -> Value {
    json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params})
}

pub fn initialize_request(id: i64, version: &str) -> Value {
    rpc(
        id,
        "initialize",
        &json!({
            "protocolVersion": PROTOCOL_VERSION,
            "capabilities": {},
            "clientInfo": {"name": "MoleCP", "version": version},
        }),
    )
}

pub fn initialized_notification() -> Value {
    json!({"jsonrpc": "2.0", "method": "notifications/initialized"})
}

// MARK: OAuth

/// `resource_metadata="…"` of a `WWW-Authenticate: Bearer …` header (RFC 9728).
pub fn resource_metadata_url(www_authenticate: &str) -> Option<String> {
    let start = www_authenticate.find("resource_metadata=")? + "resource_metadata=".len();
    let rest = &www_authenticate[start..];
    let value = if let Some(quoted) = rest.strip_prefix('"') {
        quoted.split('"').next()?
    } else {
        rest.split([',', ' ']).next()?
    };
    (!value.is_empty()).then(|| value.to_owned())
}

/// `scheme://host[:port]` of a URL.
pub fn origin(url: &str) -> Option<String> {
    let (scheme, rest) = url.split_once("://")?;
    let authority = rest.split(['/', '?', '#']).next()?;
    (!authority.is_empty()).then(|| format!("{scheme}://{authority}"))
}

/// Path of a URL without query (`/mcp`), empty for the root.
fn path_of(url: &str) -> String {
    let rest = url.split_once("://").map_or(url, |(_, r)| r);
    let path = rest.find('/').map_or("", |i| &rest[i..]);
    path.split(['?', '#'])
        .next()
        .unwrap_or_default()
        .trim_end_matches('/')
        .to_owned()
}

/// Where the protected-resource metadata lives when the server does not say it (RFC 9728: well-known path in front
/// of the resource path), then the plain well-known URL.
pub fn resource_metadata_candidates(mcp_url: &str) -> Vec<String> {
    let Some(origin) = origin(mcp_url) else {
        return Vec::new();
    };
    let path = path_of(mcp_url);
    let mut list = Vec::new();
    if !path.is_empty() {
        list.push(format!("{origin}/.well-known/oauth-protected-resource{path}"));
    }
    list.push(format!("{origin}/.well-known/oauth-protected-resource"));
    list
}

/// Authorization server metadata URLs of an issuer (RFC 8414, then `OpenID` Connect discovery).
pub fn auth_server_metadata_candidates(issuer: &str) -> Vec<String> {
    let Some(origin) = origin(issuer) else {
        return Vec::new();
    };
    let path = path_of(issuer);
    let mut list = vec![format!("{origin}/.well-known/oauth-authorization-server{path}")];
    if !path.is_empty() {
        list.push(format!("{origin}/.well-known/oauth-authorization-server"));
    }
    list.push(format!("{origin}{path}/.well-known/openid-configuration"));
    list
}

/// Endpoints of an authorization server.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AuthServer {
    pub authorization_endpoint: String,
    pub token_endpoint: String,
    pub registration_endpoint: Option<String>,
}

/// Reads authorization server metadata; every endpoint must be an http(s) URL.
pub fn parse_auth_server(metadata: &Value) -> Result<AuthServer, String> {
    let url = |key: &str| -> Option<String> {
        metadata
            .get(key)
            .and_then(Value::as_str)
            .filter(|u| molecp_core::connections::is_web_url(u))
            .map(str::to_owned)
    };
    let methods = metadata
        .get("code_challenge_methods_supported")
        .and_then(Value::as_array);
    if methods.is_some_and(|m| !m.iter().any(|x| x.as_str() == Some("S256"))) {
        return Err("The login server does not support PKCE (S256)".into());
    }
    Ok(AuthServer {
        authorization_endpoint: url("authorization_endpoint")
            .ok_or("The login server has no authorization endpoint")?,
        token_endpoint: url("token_endpoint").ok_or("The login server has no token endpoint")?,
        registration_endpoint: url("registration_endpoint"),
    })
}

/// A login endpoint from the server's metadata (authorization, token, registration) may be used: https, loopback, or
/// plain http on the MCP server's own host when the MCP URL itself is http (the user saw that warning already –
/// ADR 0046). An https MCP server pointing its token endpoint to http on another host would send the code and the
/// tokens unencrypted, and the metadata gives no moment for a warning – so that is refused.
pub fn login_endpoint_allowed(endpoint: &str, mcp_url: &str) -> bool {
    let lowered = endpoint.to_ascii_lowercase();
    if lowered.starts_with("https://") || molecp_core::connections::is_loopback_url(endpoint) {
        return true;
    }
    let host = molecp_core::connections::url_host(endpoint);
    mcp_url.to_ascii_lowercase().starts_with("http://")
        && !host.is_empty()
        && host == molecp_core::connections::url_host(mcp_url)
}

/// The protected resource metadata named in `WWW-Authenticate` must come from the MCP server itself (same origin):
/// otherwise a server could make MoleCP fetch any URL, also inside the local network (audit 2026-11-30, ADR 0046).
pub fn same_origin(a: &str, b: &str) -> bool {
    origin(a).is_some_and(|o| Some(o.to_ascii_lowercase()) == origin(b).map(|x| x.to_ascii_lowercase()))
}

/// URL-safe base64 without padding (PKCE, state).
pub fn base64url(bytes: &[u8]) -> String {
    const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let n = (u32::from(chunk[0]) << 16)
            | (u32::from(chunk.get(1).copied().unwrap_or(0)) << 8)
            | u32::from(chunk.get(2).copied().unwrap_or(0));
        let count = chunk.len() + 1;
        for i in 0..count {
            out.push(char::from(ALPHABET[((n >> (18 - 6 * i)) & 63) as usize]));
        }
    }
    out
}

/// PKCE S256 challenge of a verifier.
pub fn pkce_challenge(verifier: &str) -> String {
    base64url(&Sha256::digest(verifier.as_bytes()))
}

/// Percent-encoding of a query / form value (RFC 3986 unreserved characters stay).
pub fn percent_encode(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for b in value.bytes() {
        if b.is_ascii_alphanumeric() || b"-._~".contains(&b) {
            out.push(char::from(b));
        } else {
            let _ = write!(out, "%{b:02X}");
        }
    }
    out
}

/// `a=1&b=x%20y` (also the body of `application/x-www-form-urlencoded`).
pub fn form(pairs: &[(&str, &str)]) -> String {
    pairs
        .iter()
        .map(|(k, v)| format!("{}={}", percent_encode(k), percent_encode(v)))
        .collect::<Vec<_>>()
        .join("&")
}

/// The authorization URL the browser opens.
pub fn authorize_url(endpoint: &str, params: &[(&str, &str)]) -> String {
    let sep = if endpoint.contains('?') { '&' } else { '?' };
    format!("{endpoint}{sep}{}", form(params))
}

/// Decodes `%XX` and `+` of a query value. Works on bytes: slicing the `str` after a `%` panicked when a multi-byte
/// character followed ("%aé" from any local process on the login port, audit 2026-11-30).
pub fn percent_decode(value: &str) -> String {
    fn hex(b: u8) -> Option<u8> {
        char::from(b).to_digit(16).and_then(|d| u8::try_from(d).ok())
    }
    let bytes = value.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'+' => out.push(b' '),
            b'%' => match (
                bytes.get(i + 1).copied().and_then(hex),
                bytes.get(i + 2).copied().and_then(hex),
            ) {
                (Some(high), Some(low)) => {
                    out.push(high << 4 | low);
                    i += 2;
                }
                _ => out.push(b'%'),
            },
            b => out.push(b),
        }
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// Query parameters of the request line the loopback listener received (`GET /callback?code=…&state=… HTTP/1.1`).
pub fn callback_params(request_line: &str) -> Option<BTreeMap<String, String>> {
    let target = request_line.strip_prefix("GET ")?.split(' ').next()?;
    let (path, query) = target.split_once('?')?;
    if path != "/callback" {
        return None;
    }
    Some(
        query
            .split('&')
            .filter_map(|p| p.split_once('='))
            .map(|(k, v)| (percent_decode(k), percent_decode(v)))
            .collect(),
    )
}

/// Tokens of a remote MCP login (stored as JSON in the secret store – never in files or the UI).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct Tokens {
    pub access_token: String,
    #[serde(default)]
    pub refresh_token: Option<String>,
    /// Unix seconds; 0 = unknown.
    #[serde(default)]
    pub expires_at: u64,
    pub client_id: String,
    pub token_endpoint: String,
}

impl Tokens {
    /// From a token endpoint answer; keeps the previous refresh token when the server sends none.
    pub fn from_answer(
        answer: &Value,
        now: u64,
        client_id: &str,
        token_endpoint: &str,
        previous: Option<&str>,
    ) -> Option<Self> {
        let access = answer.get("access_token")?.as_str()?.to_owned();
        let expires_in = answer.get("expires_in").and_then(Value::as_u64).unwrap_or(0);
        Some(Self {
            access_token: access,
            refresh_token: answer
                .get("refresh_token")
                .and_then(Value::as_str)
                .map(str::to_owned)
                .or_else(|| previous.map(str::to_owned)),
            expires_at: if expires_in == 0 { 0 } else { now + expires_in },
            client_id: client_id.to_owned(),
            token_endpoint: token_endpoint.to_owned(),
        })
    }

    /// Expired or expiring within a minute.
    pub fn expired(&self, now: u64) -> bool {
        self.expires_at != 0 && now + 60 >= self.expires_at
    }
}

// MARK: tool review

/// A tool of a remote MCP server as `tools/list` describes it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RemoteTool {
    pub name: String,
    #[serde(default)]
    pub description: String,
    /// `inputSchema` as compact JSON text.
    #[serde(default)]
    pub schema: String,
    /// The server's `annotations.readOnlyHint` – only a suggestion.
    #[serde(default)]
    pub read_only_hint: Option<bool>,
}

impl RemoteTool {
    /// Changes when name, description or schema change – a changed tool needs a new review.
    pub fn fingerprint(&self) -> String {
        let digest = Sha256::digest(format!("{}\0{}\0{}", self.name, self.description, self.schema).as_bytes());
        base64url(&digest[..12])
    }
}

/// The tools of a `tools/list` result (invalid entries skipped).
pub fn parse_tools(result: &Value) -> Vec<RemoteTool> {
    result
        .get("tools")
        .and_then(Value::as_array)
        .map(|list| {
            list.iter()
                .filter_map(|t| {
                    let name = t.get("name")?.as_str()?;
                    if !valid_tool_name(name) {
                        return None;
                    }
                    Some(RemoteTool {
                        name: name.to_owned(),
                        description: t
                            .get("description")
                            .and_then(Value::as_str)
                            .unwrap_or_default()
                            .to_owned(),
                        schema: t.get("inputSchema").map(Value::to_string).unwrap_or_default(),
                        read_only_hint: t
                            .get("annotations")
                            .and_then(|a| a.get("readOnlyHint"))
                            .and_then(Value::as_bool),
                    })
                })
                .collect()
        })
        .unwrap_or_default()
}

/// MCP tool names: letters, digits, `_`, `-`, `.`, at most 64 characters.
pub fn valid_tool_name(name: &str) -> bool {
    !name.is_empty() && name.len() <= 64 && name.chars().all(|c| c.is_ascii_alphanumeric() || "_-.".contains(c))
}

/// The user's decision for one tool.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Access {
    Read,
    Write,
    /// Not offered and refused when called (ADR 0060: one term with API operations; `blocked` of older builds).
    #[serde(alias = "blocked")]
    Excluded,
}

/// A reviewed tool: the decision is bound to the fingerprint it was made for.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Reviewed {
    pub fingerprint: String,
    pub access: Access,
}

/// State of a tool for the review and the gateway.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum ToolState {
    /// Never reviewed – suggestion from `readOnlyHint` (read only when the server says so, else write).
    New(Access),
    /// Reviewed, but the tool changed since.
    Changed(Access),
    Confirmed(Access),
}

impl ToolState {
    pub fn of(tool: &RemoteTool, review: Option<&Reviewed>) -> Self {
        let suggestion = if tool.read_only_hint == Some(true) {
            Access::Read
        } else {
            Access::Write
        };
        match review {
            None => Self::New(suggestion),
            Some(r) if r.fingerprint != tool.fingerprint() => Self::Changed(r.access),
            Some(r) => Self::Confirmed(r.access),
        }
    }

    /// Offered to AI assistants: confirmed for read, or for write while write access is on.
    pub fn offered(self, write_enabled: bool) -> Option<Access> {
        match self {
            Self::Confirmed(Access::Read) => Some(Access::Read),
            Self::Confirmed(Access::Write) if write_enabled => Some(Access::Write),
            _ => None,
        }
    }
}

/// Remote tools whose name or description contain one of the keywords (≥ 3 characters, case-insensitive) – a
/// `find_data` answer points to them (ADR 0034). `tools`: `(gateway name, description)`.
pub fn matching_tools<'a>(keywords: &str, tools: &'a [(String, String)]) -> Vec<&'a (String, String)> {
    let words: Vec<String> = keywords
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| w.chars().count() >= 3)
        .map(str::to_lowercase)
        .collect();
    tools
        .iter()
        .filter(|(name, description)| {
            let hay = format!("{name} {description}").to_lowercase();
            words.iter().any(|w| hay.contains(w.as_str()))
        })
        .collect()
}

/// Name of a remote tool towards the AI client: `<connection>__<module>__<tool>` with characters outside
/// `[A-Za-z0-9_-]` replaced, at most 64 characters (a hash keeps long names unique).
pub fn gateway_name(connection: &str, module: &str, tool: &str) -> String {
    let clean = |s: &str| -> String {
        s.chars()
            .map(|c| {
                if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                    c
                } else {
                    '_'
                }
            })
            .collect()
    };
    let name = format!("{}__{}__{}", clean(connection), clean(module), clean(tool));
    if name.len() <= 64 {
        return name;
    }
    let hash = base64url(&Sha256::digest(name.as_bytes())[..6]).replace(['-', '_'], "x");
    format!("{}_{hash}", &name[..55])
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn http_and_sse() {
        let raw = "HTTP/1.1 100 Continue\r\n\r\nHTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nMcp-Session-Id: abc\r\n\r\n\
                   event: message\ndata: {\"jsonrpc\":\"2.0\",\"method\":\"x\"}\n\ndata: {\"jsonrpc\":\"2.0\",\"id\":3,\n\
                   data: \"result\":{\"ok\":1}}\n\n";
        let r = parse_http(raw).unwrap();
        assert_eq!(r.status, 200);
        assert_eq!(r.header("mcp-session-id"), Some("abc"));
        assert_eq!(rpc_result(&r, 3).unwrap(), json!({"ok": 1}));
        let plain = parse_http("HTTP/2 200\ncontent-type: application/json\n\n{\"jsonrpc\":\"2.0\",\"id\":1,\"error\":{\"message\":\"nope\"}}").unwrap();
        assert_eq!(rpc_result(&plain, 1).unwrap_err(), "MCP error: nope");
        assert!(parse_http("garbage").is_none());
    }

    #[test]
    fn oauth_helpers() {
        // RFC 7636 appendix B
        assert_eq!(
            pkce_challenge("dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk"),
            "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM"
        );
        assert_eq!(base64url(b"ab"), "YWI");
        assert_eq!(percent_encode("a b/c"), "a%20b%2Fc");
        assert_eq!(percent_decode("a%20b+c"), "a b c");
        // login endpoints: no downgrade to http (ADR 0046)
        assert!(login_endpoint_allowed(
            "https://auth.example.test/token",
            "https://mcp.example.test/mcp"
        ));
        assert!(login_endpoint_allowed(
            "http://127.0.0.1:48980/token",
            "http://127.0.0.1:48980/mcp"
        ));
        assert!(!login_endpoint_allowed(
            "http://auth.example.test/token",
            "https://mcp.example.test/mcp"
        ));
        assert!(login_endpoint_allowed(
            "http://mcp.example.test:9000/token",
            "http://mcp.example.test:8080/mcp"
        ));
        assert!(!login_endpoint_allowed(
            "http://other.example.test/token",
            "http://mcp.example.test/mcp"
        ));
        assert!(same_origin(
            "https://MCP.example.test/.well-known/x",
            "https://mcp.example.test/mcp"
        ));
        assert!(!same_origin(
            "http://192.0.2.1/.well-known/x",
            "https://mcp.example.test/mcp"
        ));
        // multi-byte characters after "%" must not panic (audit 2026-11-30)
        assert_eq!(percent_decode("%a\u{e9}"), "%a\u{e9}");
        assert_eq!(percent_decode("x%"), "x%");
        assert_eq!(percent_decode("%C3%A4%+1"), "\u{e4}% 1");
        assert!(callback_params("GET /callback?state=%a\u{e9} HTTP/1.1").is_some());
        assert_eq!(
            resource_metadata_url(
                r#"Bearer error="invalid_token", resource_metadata="https://x/.well-known/oauth-protected-resource""#
            )
            .as_deref(),
            Some("https://x/.well-known/oauth-protected-resource")
        );
        assert_eq!(
            resource_metadata_candidates("http://mcp.molecp.test:8080/mcp"),
            [
                "http://mcp.molecp.test:8080/.well-known/oauth-protected-resource/mcp",
                "http://mcp.molecp.test:8080/.well-known/oauth-protected-resource"
            ]
        );
        assert_eq!(
            auth_server_metadata_candidates("https://a.example")[0],
            "https://a.example/.well-known/oauth-authorization-server"
        );
        let p = callback_params("GET /callback?code=c%2F1&state=s HTTP/1.1").unwrap();
        assert_eq!(p.get("code").map(String::as_str), Some("c/1"));
        assert!(callback_params("GET /other?code=1 HTTP/1.1").is_none());
        let meta = json!({"authorization_endpoint": "https://a/auth", "token_endpoint": "https://a/token",
            "code_challenge_methods_supported": ["S256"]});
        assert!(parse_auth_server(&meta).is_ok());
        let bad = json!({"authorization_endpoint": "javascript:x", "token_endpoint": "https://a/token"});
        assert!(parse_auth_server(&bad).is_err());
        let t = Tokens::from_answer(
            &json!({"access_token": "A", "expires_in": 100}),
            1000,
            "c",
            "https://a/token",
            Some("R"),
        )
        .unwrap();
        assert_eq!(t.refresh_token.as_deref(), Some("R"));
        assert!(!t.expired(1000) && t.expired(1050));
    }

    #[test]
    fn review_states() {
        let tools = parse_tools(&json!({"tools": [
            {"name": "query", "description": "Read", "inputSchema": {"type": "object"}, "annotations": {"readOnlyHint": true}},
            {"name": "drop", "description": "Drops"},
            {"name": "bad name!"},
        ]}));
        assert_eq!(tools.len(), 2);
        assert_eq!(ToolState::of(&tools[0], None), ToolState::New(Access::Read));
        assert_eq!(ToolState::of(&tools[1], None), ToolState::New(Access::Write));
        let reviewed = Reviewed {
            fingerprint: tools[0].fingerprint(),
            access: Access::Read,
        };
        assert_eq!(
            ToolState::of(&tools[0], Some(&reviewed)).offered(false),
            Some(Access::Read)
        );
        let mut changed = tools[0].clone();
        changed.description = "Now it deletes".into();
        assert_eq!(
            ToolState::of(&changed, Some(&reviewed)),
            ToolState::Changed(Access::Read)
        );
        assert_eq!(
            ToolState::of(&changed, Some(&reviewed)).offered(true),
            None,
            "a changed tool is blocked"
        );
        let write = Reviewed {
            fingerprint: tools[1].fingerprint(),
            access: Access::Write,
        };
        assert_eq!(ToolState::of(&tools[1], Some(&write)).offered(false), None);
        assert_eq!(
            ToolState::of(&tools[1], Some(&write)).offered(true),
            Some(Access::Write)
        );
        assert_eq!(
            gateway_name("dev-mysql1", "common", "query"),
            "dev-mysql1__common__query"
        );
        assert_eq!(gateway_name("a.b", "m", "t"), "a_b__m__t");
        assert_eq!(gateway_name(&"x".repeat(80), "m", "t").len(), 64);
        let tools = vec![
            ("a__m__list_tables".to_owned(), "Lists the warehouse tables".to_owned()),
            ("a__m__ping".to_owned(), "Health".to_owned()),
        ];
        assert_eq!(matching_tools("warehouse stock", &tools).len(), 1);
        assert!(matching_tools("a b", &tools).is_empty(), "short words are ignored");
    }
}
