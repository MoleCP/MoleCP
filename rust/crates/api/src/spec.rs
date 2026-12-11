//! The description model (ADR 0060): `OpenAPI` 3.0 / 3.1 and Swagger 2.0 read into one `ApiSpec` – operations with
//! their parameters, request body and answers, named schemas, security schemes. This is what the data catalog stores
//! (`catalog/api-<connection id>@<module>.json`) and what every later step works on; the original text is not kept.
//!
//! The description is untrusted: `$ref` is followed only inside the document (`#/…` – a description never makes
//! the app fetch other URLs), cycles are cut, sizes are capped, and `servers` / `host` are only suggestions for the
//! module's `base-url` – never a target.

use std::collections::{BTreeMap, HashSet};
use std::fmt;
use std::fmt::Write as _;

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use sha2::{Digest as _, Sha256};

use crate::yaml;

/// Most operations of one description.
pub const MAX_OPERATIONS: usize = 5_000;
/// Longest text kept for a summary / description (characters).
const MAX_TEXT: usize = 4_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum SpecFormat {
    Swagger2,
    OpenApi30,
    OpenApi31,
}

impl SpecFormat {
    pub fn title(self) -> &'static str {
        match self {
            Self::Swagger2 => "Swagger 2.0",
            Self::OpenApi30 => "OpenAPI 3.0",
            Self::OpenApi31 => "OpenAPI 3.1",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "UPPERCASE")]
pub enum Method {
    Get,
    Head,
    Options,
    Post,
    Put,
    Patch,
    Delete,
    Trace,
}

impl Method {
    pub const ALL: [Method; 8] = [
        Method::Get,
        Method::Head,
        Method::Options,
        Method::Post,
        Method::Put,
        Method::Patch,
        Method::Delete,
        Method::Trace,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Get => "GET",
            Self::Head => "HEAD",
            Self::Options => "OPTIONS",
            Self::Post => "POST",
            Self::Put => "PUT",
            Self::Patch => "PATCH",
            Self::Delete => "DELETE",
            Self::Trace => "TRACE",
        }
    }

    /// Case-insensitive.
    pub fn parse(text: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|m| m.as_str().eq_ignore_ascii_case(text))
    }

    /// GET, HEAD and OPTIONS do not change data by HTTP's definition – the proposal for the review (ADR 0060).
    pub fn is_safe(self) -> bool {
        matches!(self, Self::Get | Self::Head | Self::Options)
    }
}

impl fmt::Display for Method {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ParamIn {
    Path,
    Query,
    Header,
    Cookie,
}

impl ParamIn {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Path => "path",
            Self::Query => "query",
            Self::Header => "header",
            Self::Cookie => "cookie",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Parameter {
    pub name: String,
    #[serde(rename = "in")]
    pub location: ParamIn,
    #[serde(default)]
    pub required: bool,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub description: String,
    /// The schema with named references as `{"$ref": "<name>"}`.
    #[serde(default, skip_serializing_if = "Value::is_null")]
    pub schema: Value,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RequestBody {
    pub content_type: String,
    #[serde(default)]
    pub required: bool,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub description: String,
    #[serde(default, skip_serializing_if = "Value::is_null")]
    pub schema: Value,
}

impl RequestBody {
    /// `application/x-www-form-urlencoded` (and Swagger 2 `formData`).
    pub fn is_form(&self) -> bool {
        self.content_type
            .eq_ignore_ascii_case("application/x-www-form-urlencoded")
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Response {
    pub status: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub description: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub content_type: Option<String>,
    #[serde(default, skip_serializing_if = "Value::is_null")]
    pub schema: Value,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Operation {
    /// The description's `operationId` when usable and unique, else made from method + path.
    pub id: String,
    pub method: Method,
    /// Path template as written (`/invoices/{id}`), relative to the module's `base-url`.
    pub path: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub summary: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub description: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tags: Vec<String>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub deprecated: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub parameters: Vec<Parameter>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub body: Option<RequestBody>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub responses: Vec<Response>,
    /// Hash of what the operation does (method, path, parameters, body) – a review is bound to it (ADR 0034 rule).
    pub fingerprint: String,
}

impl Operation {
    /// `GET /invoices/{id}`
    pub fn label(&self) -> String {
        format!("{} {}", self.method, self.path)
    }

    /// The path template's segments (empty ones dropped).
    pub fn segments(&self) -> Vec<&str> {
        self.path.split('/').filter(|s| !s.is_empty()).collect()
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SecurityScheme {
    pub name: String,
    /// What it is, in words: "API key in header X-Api-Key", "HTTP bearer", "OAuth 2 (authorizationCode)", …
    pub text: String,
    /// The `auth` value the module editor proposes (`api-key`, `bearer`, `basic`, `digest`, `oauth-client`,
    /// `oauth-code`, `oauth-device`, `oidc`, `mtls`).
    pub suggested: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub key_in: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub key_name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub token_url: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub authorization_url: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub discovery_url: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub scopes: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TagInfo {
    pub name: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub description: String,
}

/// A read description.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ApiSpec {
    pub format: SpecFormat,
    pub title: String,
    #[serde(default)]
    pub version: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub description: String,
    /// `servers` / `host` + `basePath` – suggestions for `base-url` only.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub servers: Vec<String>,
    #[serde(default)]
    pub tags: Vec<TagInfo>,
    pub operations: Vec<Operation>,
    /// Named schemas (`components/schemas`, `definitions`) with references as `{"$ref": "<name>"}`.
    #[serde(default)]
    pub schemas: BTreeMap<String, Value>,
    #[serde(default)]
    pub security: Vec<SecurityScheme>,
}

impl ApiSpec {
    pub fn operation(&self, id: &str) -> Option<&Operation> {
        self.operations.iter().find(|o| o.id == id)
    }

    /// Tags in the description's order, then the ones only operations name, then "" for untagged operations.
    pub fn tag_names(&self) -> Vec<String> {
        let mut out: Vec<String> = self.tags.iter().map(|t| t.name.clone()).collect();
        for op in &self.operations {
            let names = if op.tags.is_empty() {
                vec![String::new()]
            } else {
                op.tags.clone()
            };
            for t in names {
                if !out.contains(&t) {
                    out.push(t);
                }
            }
        }
        out
    }
}

/// Hex SHA-256 of bytes (the description's original text, fingerprints).
pub fn sha256_hex(bytes: &[u8]) -> String {
    Sha256::digest(bytes).iter().fold(String::new(), |mut out, b| {
        let _ = write!(out, "{b:02x}");
        out
    })
}

/// Reads a description text (JSON or YAML).
pub fn parse(text: &str) -> Result<ApiSpec, String> {
    let root = yaml::parse_document(text)?;
    from_value(&root)
}

fn text_of(v: &Value, key: &str) -> String {
    let s = v.get(key).and_then(Value::as_str).unwrap_or_default();
    clip(s)
}

fn clip(s: &str) -> String {
    let s: String = s
        .chars()
        .filter(|c| !c.is_control() || matches!(c, '\n' | '\t'))
        .collect();
    if s.chars().count() > MAX_TEXT {
        s.chars().take(MAX_TEXT).collect::<String>() + "…"
    } else {
        s
    }
}

/// Reads the parsed document.
pub fn from_value(root: &Value) -> Result<ApiSpec, String> {
    let format = if root
        .get("swagger")
        .and_then(Value::as_str)
        .is_some_and(|v| v.starts_with('2'))
    {
        SpecFormat::Swagger2
    } else {
        match root.get("openapi").and_then(Value::as_str) {
            Some(v) if v.starts_with("3.0") => SpecFormat::OpenApi30,
            Some(v) if v.starts_with("3.") => SpecFormat::OpenApi31,
            Some(v) => return Err(format!("OpenAPI version {v} is not supported (2.0, 3.0 and 3.1 are)")),
            None => return Err("This is not an OpenAPI or Swagger description (no `openapi` / `swagger` key)".into()),
        }
    };
    let info = root.get("info").cloned().unwrap_or(Value::Null);
    let mut schemas = BTreeMap::new();
    let named = if format == SpecFormat::Swagger2 {
        root.get("definitions")
    } else {
        root.get("components").and_then(|c| c.get("schemas"))
    };
    if let Some(Value::Object(map)) = named {
        for (name, schema) in map {
            schemas.insert(name.clone(), normalize_refs(schema, 0));
        }
    }
    let paths = root
        .get("paths")
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_default();
    let mut operations = Vec::new();
    let mut ids = HashSet::new();
    for (path, item) in &paths {
        if !path.starts_with('/') || path.chars().any(char::is_control) {
            continue;
        }
        let item = resolve(root, item);
        let shared: Vec<Value> = item
            .get("parameters")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        for method in Method::ALL {
            let Some(op) = item.get(method.as_str().to_ascii_lowercase()) else {
                continue;
            };
            if operations.len() >= MAX_OPERATIONS {
                return Err(format!("The description has more than {MAX_OPERATIONS} operations"));
            }
            operations.push(operation(
                root,
                format,
                method,
                path,
                &resolve(root, op),
                &shared,
                &mut ids,
            ));
        }
    }
    let tags = root
        .get("tags")
        .and_then(Value::as_array)
        .map(|tags| {
            tags.iter()
                .filter_map(|t| {
                    let name = t.get("name")?.as_str()?;
                    Some(TagInfo {
                        name: clip(name),
                        description: text_of(t, "description"),
                    })
                })
                .collect()
        })
        .unwrap_or_default();
    Ok(ApiSpec {
        format,
        title: Some(text_of(&info, "title"))
            .filter(|t| !t.is_empty())
            .unwrap_or_else(|| "API".into()),
        version: match info.get("version") {
            Some(Value::String(s)) => clip(s),
            Some(Value::Number(n)) => n.to_string(),
            _ => String::new(),
        },
        description: text_of(&info, "description"),
        servers: servers(root, format),
        tags,
        operations,
        schemas,
        security: security(root, format),
    })
}

fn servers(root: &Value, format: SpecFormat) -> Vec<String> {
    if format == SpecFormat::Swagger2 {
        let Some(host) = root.get("host").and_then(Value::as_str) else {
            return Vec::new();
        };
        let base = root.get("basePath").and_then(Value::as_str).unwrap_or("");
        let schemes: Vec<&str> = root
            .get("schemes")
            .and_then(Value::as_array)
            .map_or_else(|| vec!["https"], |s| s.iter().filter_map(Value::as_str).collect());
        return schemes
            .into_iter()
            .filter(|s| matches!(*s, "http" | "https"))
            .map(|s| format!("{s}://{host}{base}"))
            .filter(|u| !u.chars().any(char::is_control))
            .collect();
    }
    root.get("servers")
        .and_then(Value::as_array)
        .map(|list| {
            list.iter()
                .filter_map(|s| s.get("url")?.as_str())
                .filter(|u| !u.chars().any(char::is_control))
                .map(str::to_owned)
                .collect()
        })
        .unwrap_or_default()
}

/// Follows a `$ref` inside the document (several hops, at most 16); anything else stays as it is.
fn resolve(root: &Value, value: &Value) -> Value {
    let mut current = value.clone();
    for _ in 0..16 {
        let Some(r) = current.get("$ref").and_then(Value::as_str) else {
            return current;
        };
        match pointer(root, r) {
            Some(v) => current = v.clone(),
            None => return Value::Null,
        }
    }
    Value::Null
}

/// `#/a/b~1c` → the value (JSON pointer escapes); refs to other documents are not followed.
fn pointer<'a>(root: &'a Value, reference: &str) -> Option<&'a Value> {
    let path = reference.strip_prefix('#')?;
    if path.is_empty() {
        return Some(root);
    }
    root.pointer(path)
}

/// Named schema references (`#/components/schemas/X`, `#/definitions/X`) become `{"$ref": "X"}`; other in-document
/// references stay; foreign ones (`other.yaml#/…`, URLs) become `{"x-unresolved": …}`.
fn normalize_refs(value: &Value, depth: usize) -> Value {
    if depth > yaml::MAX_DEPTH {
        return Value::Null;
    }
    match value {
        Value::Object(map) => {
            if let Some(r) = map.get("$ref").and_then(Value::as_str) {
                if let Some(name) = r
                    .strip_prefix("#/components/schemas/")
                    .or_else(|| r.strip_prefix("#/definitions/"))
                {
                    return json!({"$ref": unescape(name)});
                }
                return json!({"x-unresolved": r});
            }
            let mut out = Map::new();
            for (k, v) in map {
                out.insert(k.clone(), normalize_refs(v, depth + 1));
            }
            Value::Object(out)
        }
        Value::Array(items) => Value::Array(items.iter().map(|v| normalize_refs(v, depth + 1)).collect()),
        other => other.clone(),
    }
}

fn unescape(segment: &str) -> String {
    segment.replace("~1", "/").replace("~0", "~")
}

/// The schema of a value that may itself be a `$ref` to a non-schema object (parameter, body, response).
fn schema_of(value: &Value) -> Value {
    match value.get("schema") {
        Some(s) => normalize_refs(s, 0),
        None => Value::Null,
    }
}

fn valid_id(id: &str) -> bool {
    !id.is_empty() && id.len() <= 100 && id.chars().all(|c| c.is_ascii_alphanumeric() || "_-.".contains(c))
}

fn synth_id(method: Method, path: &str) -> String {
    let mut out = method.as_str().to_ascii_lowercase();
    for seg in path.split('/').filter(|s| !s.is_empty()) {
        out.push('_');
        out.extend(seg.chars().map(|c| {
            if c.is_ascii_alphanumeric() {
                c.to_ascii_lowercase()
            } else {
                '_'
            }
        }));
    }
    while out.contains("__") {
        out = out.replace("__", "_");
    }
    out.trim_end_matches('_').chars().take(100).collect()
}

fn unique(mut id: String, ids: &mut HashSet<String>) -> String {
    if ids.contains(&id) {
        let base = id.clone();
        let mut n = 2;
        while ids.contains(&id) {
            id = format!("{base}_{n}");
            n += 1;
        }
    }
    ids.insert(id.clone());
    id
}

fn parameter(root: &Value, format: SpecFormat, raw: &Value) -> Option<(Parameter, Option<Value>)> {
    let p = resolve(root, raw);
    let name = p.get("name")?.as_str()?;
    if name.is_empty() || name.len() > 200 || name.chars().any(char::is_control) {
        return None;
    }
    let location = match p.get("in")?.as_str()? {
        "path" => ParamIn::Path,
        "query" => ParamIn::Query,
        "header" => ParamIn::Header,
        "cookie" => ParamIn::Cookie,
        // Swagger 2: the body and form fields become the request body
        "body" | "formData" if format == SpecFormat::Swagger2 => return Some((placeholder(name), Some(p))),
        _ => return None,
    };
    let schema = if format == SpecFormat::Swagger2 {
        // Swagger 2 keeps type/format/enum/items on the parameter itself
        let mut s = Map::new();
        for key in [
            "type", "format", "enum", "items", "default", "minimum", "maximum", "pattern",
        ] {
            if let Some(v) = p.get(key) {
                s.insert(key.into(), normalize_refs(v, 0));
            }
        }
        Value::Object(s)
    } else {
        schema_of(&p)
    };
    Some((
        Parameter {
            name: name.to_owned(),
            location,
            required: location == ParamIn::Path || p.get("required").and_then(Value::as_bool).unwrap_or(false),
            description: text_of(&p, "description"),
            schema,
        },
        None,
    ))
}

fn placeholder(name: &str) -> Parameter {
    Parameter {
        name: name.to_owned(),
        location: ParamIn::Query,
        required: false,
        description: String::new(),
        schema: Value::Null,
    }
}

/// Preferred body media type: JSON first, then form, then the first one.
fn pick_content(content: &Map<String, Value>) -> Option<(String, Value)> {
    let order = |t: &str| {
        let t = t.to_ascii_lowercase();
        if t == "application/json" {
            0
        } else if t.ends_with("+json") || t.contains("json") {
            1
        } else if t == "application/x-www-form-urlencoded" {
            2
        } else {
            3
        }
    };
    content
        .iter()
        .filter(|(t, _)| !t.chars().any(char::is_control))
        .min_by_key(|(t, _)| order(t))
        .map(|(t, v)| (t.clone(), v.clone()))
}

fn operation(
    root: &Value,
    format: SpecFormat,
    method: Method,
    path: &str,
    op: &Value,
    shared: &[Value],
    ids: &mut HashSet<String>,
) -> Operation {
    let mut params: Vec<Parameter> = Vec::new();
    let mut swagger_body: Option<Value> = None;
    let mut form_fields: Vec<Value> = Vec::new();
    let own: Vec<Value> = op
        .get("parameters")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    for raw in shared.iter().chain(own.iter()) {
        let Some((p, swagger)) = parameter(root, format, raw) else {
            continue;
        };
        if let Some(s) = swagger {
            if s.get("in").and_then(Value::as_str) == Some("body") {
                swagger_body = Some(s);
            } else {
                form_fields.push(s);
            }
            continue;
        }
        // operation-level parameters override path-level ones with the same name + location
        params.retain(|q| !(q.name == p.name && q.location == p.location));
        params.push(p);
    }
    // a path template variable without a declared parameter is still a required path parameter
    for seg in path.split('/') {
        if let Some(name) = seg.strip_prefix('{').and_then(|s| s.strip_suffix('}'))
            && !params.iter().any(|p| p.location == ParamIn::Path && p.name == name)
        {
            params.push(Parameter {
                name: name.to_owned(),
                location: ParamIn::Path,
                required: true,
                description: String::new(),
                schema: json!({"type": "string"}),
            });
        }
    }
    let body = if format == SpecFormat::Swagger2 {
        swagger_body
            .map(|b| RequestBody {
                content_type: "application/json".into(),
                required: b.get("required").and_then(Value::as_bool).unwrap_or(false),
                description: text_of(&b, "description"),
                schema: schema_of(&b),
            })
            .or_else(|| {
                (!form_fields.is_empty()).then(|| {
                    let mut props = Map::new();
                    let mut required = Vec::new();
                    for f in &form_fields {
                        let Some(name) = f.get("name").and_then(Value::as_str) else {
                            continue;
                        };
                        let mut s = Map::new();
                        for key in ["type", "format", "enum", "items", "description"] {
                            if let Some(v) = f.get(key) {
                                s.insert(key.into(), v.clone());
                            }
                        }
                        props.insert(name.into(), Value::Object(s));
                        if f.get("required").and_then(Value::as_bool).unwrap_or(false) {
                            required.push(Value::String(name.into()));
                        }
                    }
                    RequestBody {
                        content_type: "application/x-www-form-urlencoded".into(),
                        required: !required.is_empty(),
                        description: String::new(),
                        schema: json!({"type": "object", "properties": props, "required": required}),
                    }
                })
            })
    } else {
        op.get("requestBody").map(|b| resolve(root, b)).and_then(|b| {
            let content = b.get("content")?.as_object()?;
            let (content_type, media) = pick_content(content)?;
            Some(RequestBody {
                content_type,
                required: b.get("required").and_then(Value::as_bool).unwrap_or(false),
                description: text_of(&b, "description"),
                schema: schema_of(&media),
            })
        })
    };
    let mut responses = Vec::new();
    if let Some(map) = op.get("responses").and_then(Value::as_object) {
        for (status, r) in map.iter().take(20) {
            let r = resolve(root, r);
            let (content_type, schema) = if format == SpecFormat::Swagger2 {
                let s = schema_of(&r);
                ((!s.is_null()).then(|| "application/json".to_owned()), s)
            } else {
                match r.get("content").and_then(Value::as_object).and_then(pick_content) {
                    Some((t, media)) => (Some(t), schema_of(&media)),
                    None => (None, Value::Null),
                }
            };
            responses.push(Response {
                status: clip(status),
                description: text_of(&r, "description"),
                content_type,
                schema,
            });
        }
    }
    let wanted = op.get("operationId").and_then(Value::as_str).filter(|id| valid_id(id));
    let id = match wanted {
        Some(id) if !ids.contains(id) => unique(id.to_owned(), ids),
        _ => unique(synth_id(method, path), ids),
    };
    let tags = op
        .get("tags")
        .and_then(Value::as_array)
        .map(|t| t.iter().filter_map(Value::as_str).map(clip).collect())
        .unwrap_or_default();
    let fingerprint = sha256_hex(
        json!({"m": method.as_str(), "p": path, "params": params, "body": body})
            .to_string()
            .as_bytes(),
    )[..16]
        .to_owned();
    Operation {
        id,
        method,
        path: path.to_owned(),
        summary: text_of(op, "summary"),
        description: text_of(op, "description"),
        tags,
        deprecated: op.get("deprecated").and_then(Value::as_bool).unwrap_or(false),
        parameters: params,
        body,
        responses,
        fingerprint,
    }
}

fn security(root: &Value, format: SpecFormat) -> Vec<SecurityScheme> {
    let map = if format == SpecFormat::Swagger2 {
        root.get("securityDefinitions")
    } else {
        root.get("components").and_then(|c| c.get("securitySchemes"))
    };
    let Some(map) = map.and_then(Value::as_object) else {
        return Vec::new();
    };
    let s = |v: &Value, k: &str| v.get(k).and_then(Value::as_str).map(clip);
    map.iter()
        .map(|(name, raw)| {
            let v = resolve(root, raw);
            let kind = v.get("type").and_then(Value::as_str).unwrap_or_default();
            let mut out = SecurityScheme {
                name: clip(name),
                text: String::new(),
                suggested: String::new(),
                key_in: None,
                key_name: None,
                token_url: None,
                authorization_url: None,
                discovery_url: None,
                scopes: Vec::new(),
            };
            match kind {
                "apiKey" => {
                    out.key_in = s(&v, "in");
                    out.key_name = s(&v, "name");
                    out.text = format!(
                        "API key in {} {}",
                        out.key_in.as_deref().unwrap_or("header"),
                        out.key_name.as_deref().unwrap_or("")
                    );
                    out.suggested = "api-key".into();
                }
                "http" => {
                    let scheme = s(&v, "scheme").unwrap_or_default().to_ascii_lowercase();
                    out.text = format!("HTTP {scheme}");
                    out.suggested = match scheme.as_str() {
                        "basic" => "basic",
                        "digest" => "digest",
                        "negotiate" => "negotiate",
                        "ntlm" => "ntlm",
                        _ => "bearer",
                    }
                    .into();
                }
                "basic" => {
                    out.text = "HTTP basic".into();
                    out.suggested = "basic".into();
                }
                "mutualTLS" => {
                    out.text = "Client certificate (mutual TLS)".into();
                    out.suggested = "mtls".into();
                }
                "openIdConnect" => {
                    out.discovery_url = s(&v, "openIdConnectUrl");
                    out.text = "OpenID Connect".into();
                    out.suggested = "oidc".into();
                }
                "oauth2" => {
                    let flows: Vec<(String, Value)> = if format == SpecFormat::Swagger2 {
                        let flow = s(&v, "flow").unwrap_or_default();
                        vec![(flow, v.clone())]
                    } else {
                        v.get("flows")
                            .and_then(Value::as_object)
                            .map(|f| f.iter().map(|(k, v)| (k.clone(), v.clone())).collect())
                            .unwrap_or_default()
                    };
                    let names: Vec<&str> = flows.iter().map(|(n, _)| n.as_str()).collect();
                    out.text = format!("OAuth 2 ({})", names.join(", "));
                    let code = flows
                        .iter()
                        .find(|(n, _)| matches!(n.as_str(), "authorizationCode" | "accessCode"));
                    let client = flows
                        .iter()
                        .find(|(n, _)| matches!(n.as_str(), "clientCredentials" | "application"));
                    let device = flows.iter().find(|(n, _)| n.contains("device"));
                    let (suggested, flow) = match (code, client, device) {
                        (Some(f), _, _) => ("oauth-code", Some(f)),
                        (None, Some(f), _) => ("oauth-client", Some(f)),
                        (None, None, Some(f)) => ("oauth-device", Some(f)),
                        _ => ("oauth-code", flows.first()),
                    };
                    out.suggested = suggested.into();
                    if let Some((_, f)) = flow {
                        out.token_url = s(f, "tokenUrl");
                        out.authorization_url = s(f, "authorizationUrl");
                        out.scopes = f
                            .get("scopes")
                            .and_then(Value::as_object)
                            .map(|m| m.keys().take(50).map(|k| clip(k)).collect())
                            .unwrap_or_default();
                    }
                }
                other => {
                    out.text = format!("Unknown kind {}", clip(other));
                }
            }
            out
        })
        .collect()
}

#[cfg(test)]
pub(crate) mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    pub(crate) const SHOP: &str = r"
openapi: 3.1.0
info: {title: Shop API, version: 2.4.0}
servers: [{url: 'https://api.example.com/v2'}]
tags: [{name: invoices}, {name: admin}]
components:
  securitySchemes:
    key: {type: apiKey, in: header, name: X-Api-Key}
    oauth:
      type: oauth2
      flows:
        clientCredentials: {tokenUrl: 'https://auth.example.com/token', scopes: {read: Read}}
  parameters:
    Id: {name: id, in: path, required: true, schema: {type: string}}
  schemas:
    Invoice:
      type: object
      properties:
        id: {type: string}
        lines: {type: array, items: {$ref: '#/components/schemas/Line'}}
    Line:
      type: object
      properties:
        invoice: {$ref: '#/components/schemas/Invoice'}
paths:
  /invoices:
    get:
      operationId: listInvoices
      tags: [invoices]
      parameters:
        - {name: status, in: query, schema: {type: string, enum: [open, paid]}}
      responses:
        '200':
          description: ok
          content: {application/json: {schema: {type: array, items: {$ref: '#/components/schemas/Invoice'}}}}
    post:
      operationId: createInvoice
      tags: [invoices]
      requestBody:
        required: true
        content: {application/json: {schema: {$ref: '#/components/schemas/Invoice'}}}
      responses: {'201': {description: created}}
  /invoices/{id}:
    parameters: [{$ref: '#/components/parameters/Id'}]
    get: {operationId: getInvoice, tags: [invoices], responses: {'200': {description: ok}}}
    delete: {operationId: deleteInvoice, tags: [invoices], responses: {'204': {description: gone}}}
  /admin/keys:
    post: {operationId: createKey, tags: [admin], responses: {'201': {description: ok}}}
";

    #[test]
    fn reads_openapi_31() {
        let spec = parse(SHOP).unwrap();
        assert_eq!(spec.format, SpecFormat::OpenApi31);
        assert_eq!(spec.title, "Shop API");
        assert_eq!(spec.version, "2.4.0");
        assert_eq!(spec.operations.len(), 5);
        let get = spec.operation("getInvoice").unwrap();
        assert_eq!(get.parameters[0].name, "id");
        assert!(get.parameters[0].required);
        let create = spec.operation("createInvoice").unwrap();
        assert_eq!(create.body.as_ref().unwrap().schema, json!({"$ref": "Invoice"}));
        assert_eq!(
            spec.schemas["Line"]["properties"]["invoice"],
            json!({"$ref": "Invoice"})
        );
        assert_eq!(spec.security.len(), 2);
        assert_eq!(
            spec.security.iter().find(|s| s.name == "key").unwrap().suggested,
            "api-key"
        );
        assert_eq!(spec.servers, ["https://api.example.com/v2"]);
    }

    #[test]
    fn reads_swagger_2() {
        let text = r##"{"swagger": "2.0", "info": {"title": "Old", "version": "1"}, "host": "api.example.com",
          "basePath": "/v1", "schemes": ["https"],
          "definitions": {"Plan": {"type": "object"}},
          "paths": {"/plans/{code}": {"get": {"parameters": [{"name": "code", "in": "path", "type": "string"}],
             "responses": {"200": {"description": "ok", "schema": {"$ref": "#/definitions/Plan"}}}},
           "put": {"parameters": [{"name": "code", "in": "path", "type": "string"},
             {"name": "plan", "in": "body", "schema": {"$ref": "#/definitions/Plan"}}], "responses": {}}},
           "/login": {"post": {"consumes": ["application/x-www-form-urlencoded"],
             "parameters": [{"name": "user", "in": "formData", "type": "string", "required": true}], "responses": {}}}}}"##;
        let spec = parse(text).unwrap();
        assert_eq!(spec.format, SpecFormat::Swagger2);
        assert_eq!(spec.servers, ["https://api.example.com/v1"]);
        let get = spec.operation("get_plans_code").unwrap();
        assert_eq!(get.responses[0].schema, json!({"$ref": "Plan"}));
        let put = spec.operation("put_plans_code").unwrap();
        assert_eq!(put.body.as_ref().unwrap().schema, json!({"$ref": "Plan"}));
        let login = spec.operation("post_login").unwrap();
        assert!(login.body.as_ref().unwrap().is_form());
    }

    #[test]
    fn foreign_refs_are_not_followed() {
        let text = r#"{"openapi": "3.0.3", "info": {"title": "x", "version": "1"}, "paths": {"/a": {"get": {
          "responses": {"200": {"description": "ok", "content": {"application/json": {"schema":
          {"$ref": "https://evil.example.com/schema.json"}}}}}}}}}"#;
        let spec = parse(text).unwrap();
        assert_eq!(
            spec.operations[0].responses[0].schema,
            json!({"x-unresolved": "https://evil.example.com/schema.json"})
        );
    }

    #[test]
    fn ids_are_unique_and_safe() {
        let text = r#"{"openapi": "3.0.0", "info": {"title": "x", "version": "1"}, "paths": {
          "/a": {"get": {"operationId": "same", "responses": {}}},
          "/b": {"get": {"operationId": "same", "responses": {}}},
          "/c": {"get": {"operationId": "bad id; rm", "responses": {}}}}}"#;
        let spec = parse(text).unwrap();
        let ids: Vec<&str> = spec.operations.iter().map(|o| o.id.as_str()).collect();
        assert_eq!(ids, ["same", "get_b", "get_c"]);
    }

    #[test]
    fn not_a_description() {
        assert!(parse("a: 1\n").is_err());
        assert!(parse("openapi: 4.0.0\ninfo: {}\n").is_err());
    }
}
