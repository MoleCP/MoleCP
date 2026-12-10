//! Team rules of API modules (ADR 0060): the `exclude:` / `include:` entries of an `api` module in connections.yaml.
//! Shared files come from chat, so the grammar is checked when a file is read (`Connection::problem`); matching them
//! against operations and requests is `molecp_api::rules` / `molecp_api::request`, which use this one parser.
//!
//! Forms: `tag:<name>`, `<operationId>`, `/path/*/x/**` (any method) and `METHOD /path` – `*` or `{name}` is one path
//! segment, `**` (last only) the rest.

/// One segment of a path pattern.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
enum Seg {
    Lit(String),
    One,
    Rest,
}

/// A segment of what a pattern is matched against: a literal, or a template variable (`{id}` – any value).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Target {
    Lit(String),
    Var,
}

/// Template segments of a path (`/invoices/{id}` → `invoices`, any).
pub fn template(path: &str) -> Vec<Target> {
    path.split('/')
        .filter(|s| !s.is_empty())
        .map(|s| {
            if s.starts_with('{') && s.ends_with('}') {
                Target::Var
            } else {
                Target::Lit(s.to_owned())
            }
        })
        .collect()
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
enum Kind {
    Tag(String),
    Operation(String),
    Path { method: Option<String>, segments: Vec<Seg> },
}

/// A parsed rule.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct ApiRule {
    text: String,
    kind: Kind,
}

const METHODS: [&str; 8] = ["GET", "HEAD", "OPTIONS", "POST", "PUT", "PATCH", "DELETE", "TRACE"];

fn name_ok(s: &str) -> bool {
    !s.is_empty() && s.len() <= 100 && s.chars().all(|c| c.is_ascii_alphanumeric() || "_-.".contains(c))
}

fn pattern(path: &str) -> Option<Vec<Seg>> {
    if path.contains(' ') || path.contains('?') || path.contains('#') || path.contains('\\') {
        return None;
    }
    let segs: Vec<&str> = path.split('/').filter(|s| !s.is_empty()).collect();
    let mut out = Vec::new();
    for (i, s) in segs.iter().enumerate() {
        out.push(match *s {
            "**" if i + 1 == segs.len() => Seg::Rest,
            "*" => Seg::One,
            s if s.starts_with('{') && s.ends_with('}') && s.len() > 2 => Seg::One,
            s if s.contains('*') || s.contains('{') || s.contains('}') || s == "." || s == ".." => return None,
            s => Seg::Lit(s.to_owned()),
        });
    }
    Some(out)
}

fn glob(pattern: &[Seg], target: &[Target]) -> bool {
    match (pattern.first(), target.first()) {
        (None, None) | (Some(Seg::Rest), _) => true,
        (Some(Seg::One), Some(_)) => glob(&pattern[1..], &target[1..]),
        (Some(Seg::Lit(p)), Some(Target::Lit(t))) => p == t && glob(&pattern[1..], &target[1..]),
        // `/customers/42` does not cover the template `/customers/{id}` (it names one customer only)
        (None, Some(_)) | (Some(_), None) | (Some(Seg::Lit(_)), Some(Target::Var)) => false,
    }
}

impl ApiRule {
    /// Anything that is not exactly one of the forms is refused (the file is untrusted).
    pub fn parse(text: &str) -> Result<Self, String> {
        let t = text.trim();
        let bad =
            || format!("invalid API rule “{t}” – use an operationId, “METHOD /path” (* and ** allowed) or tag:<name>");
        if t.is_empty() || t.len() > 300 || t.chars().any(char::is_control) {
            return Err(bad());
        }
        let kind = if let Some(tag) = t.strip_prefix("tag:") {
            let tag = tag.trim();
            if tag.is_empty() || tag.len() > 100 {
                return Err(bad());
            }
            Kind::Tag(tag.to_owned())
        } else if t.starts_with('/') {
            Kind::Path {
                method: None,
                segments: pattern(t).ok_or_else(bad)?,
            }
        } else if let Some((m, p)) = t.split_once(' ') {
            let m = m.to_ascii_uppercase();
            let p = p.trim();
            if !METHODS.contains(&m.as_str()) || !p.starts_with('/') {
                return Err(bad());
            }
            Kind::Path {
                method: Some(m),
                segments: pattern(p).ok_or_else(bad)?,
            }
        } else if name_ok(t) {
            Kind::Operation(t.to_owned())
        } else {
            return Err(bad());
        };
        Ok(Self {
            text: t.to_owned(),
            kind,
        })
    }

    pub fn text(&self) -> &str {
        &self.text
    }

    /// Does the rule name an operation (by id, tag, or method + path template)?
    pub fn matches_operation(&self, id: &str, tags: &[String], method: &str, path: &str) -> bool {
        match &self.kind {
            Kind::Tag(t) => tags.iter().any(|x| x == t),
            Kind::Operation(op) => op == id,
            Kind::Path { method: m, segments } => {
                m.as_deref().is_none_or(|m| m.eq_ignore_ascii_case(method)) && glob(segments, &template(path))
            }
        }
    }

    /// Does the rule cover a concrete request (decoded path segments)? Only path rules can – id and tag rules reach
    /// requests through the excluded operations' templates.
    pub fn matches_request(&self, method: &str, segments: &[String]) -> bool {
        match &self.kind {
            Kind::Path { method: m, segments: p } => {
                m.as_deref().is_none_or(|m| m.eq_ignore_ascii_case(method))
                    && glob(p, &segments.iter().map(|s| Target::Lit(s.clone())).collect::<Vec<_>>())
            }
            _ => false,
        }
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    #[test]
    fn forms() {
        for ok in [
            "tag:admin",
            "DELETE /**",
            "delete /invoices/*",
            "/c/{id}/p/**",
            "listInvoices",
            "/",
        ] {
            assert!(ApiRule::parse(ok).is_ok(), "{ok}");
        }
        for bad in [
            "", "FETCH /x", "GET x", "a b c", "/a/**/b", "/a/x*", "/a/..", "tag:", "x\ny", "/a?b=1", "/{",
        ] {
            assert!(ApiRule::parse(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn matching() {
        let r = ApiRule::parse("DELETE /**").unwrap();
        assert!(r.matches_operation("x", &[], "delete", "/a/{b}"));
        assert!(!r.matches_operation("x", &[], "GET", "/a"));
        let lit = ApiRule::parse("GET /invoices/42").unwrap();
        assert!(!lit.matches_operation("x", &[], "GET", "/invoices/{id}"));
        assert!(lit.matches_request("GET", &["invoices".into(), "42".into()]));
        let rest = ApiRule::parse("/admin/**").unwrap();
        assert!(rest.matches_request("POST", &["admin".into()]));
        assert!(!rest.matches_request("POST", &["administrator".into()]));
    }
}
