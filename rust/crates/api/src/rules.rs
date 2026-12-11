//! Which operations an AI assistant may use (ADR 0060): team rules from the connections file (`exclude:` /
//! `include:`), the user's review per operation on this device (Read / Write / Excluded, bound to the operation's
//! fingerprint) and the module's write switch.
//!
//! "Excluded" means invisible **and** refused (user, 2026-12-10): an excluded operation is never listed or described,
//! and the request check (`request::excluded_by`) refuses any built request that lands on an excluded route – whatever
//! operation the assistant named.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::spec::Operation;

pub use molecp_core::api_rule::ApiRule as Rule;

/// Does a team rule name this operation (by tag, id, or method + path template)?
pub fn names(rule: &Rule, op: &Operation) -> bool {
    rule.matches_operation(&op.id, &op.tags, op.method.as_str(), &op.path)
}

/// Does a concrete request path (decoded segments) fit an operation's template?
pub fn fits_template(op: &Operation, segments: &[String]) -> bool {
    let t = op.segments();
    t.len() == segments.len()
        && t.iter().zip(segments).all(|(t, s)| {
            if t.starts_with('{') && t.ends_with('}') {
                !s.is_empty()
            } else {
                *t == s
            }
        })
}

/// The team's rules of a module.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TeamRules {
    pub exclude: Vec<Rule>,
    /// Optional allowlist: when set, only matching operations exist for the AI.
    pub include: Vec<Rule>,
}

impl TeamRules {
    pub fn parse(exclude: &[String], include: &[String]) -> Result<Self, String> {
        Ok(Self {
            exclude: exclude.iter().map(|r| Rule::parse(r)).collect::<Result<_, _>>()?,
            include: include.iter().map(|r| Rule::parse(r)).collect::<Result<_, _>>()?,
        })
    }

    /// Why the team excludes this operation (the rule's text), if it does.
    pub fn excludes(&self, op: &Operation) -> Option<String> {
        if let Some(r) = self.exclude.iter().find(|r| names(r, op)) {
            return Some(r.text().to_owned());
        }
        if !self.include.is_empty() && !self.include.iter().any(|r| names(r, op)) {
            return Some("not in the include list".into());
        }
        None
    }

    /// Rules that match no operation of the description – shown as a hint (typo), never an error.
    pub fn unused<'a>(&'a self, ops: &[Operation]) -> Vec<&'a str> {
        self.exclude
            .iter()
            .chain(self.include.iter())
            .filter(|r| !ops.iter().any(|o| names(r, o)))
            .map(Rule::text)
            .collect()
    }
}

/// The user's decision for one operation (same words as the remote MCP review, ADR 0034).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Access {
    Read,
    Write,
    Excluded,
}

impl Access {
    /// Stored text; the former remote MCP word `blocked` reads as excluded.
    pub fn parse(text: &str) -> Self {
        match text {
            "read" => Self::Read,
            "write" => Self::Write,
            _ => Self::Excluded,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Read => "read",
            Self::Write => "write",
            Self::Excluded => "excluded",
        }
    }

    /// The review's proposal: GET / HEAD / OPTIONS read, everything else write.
    pub fn proposed(op: &Operation) -> Self {
        if op.method.is_safe() { Self::Read } else { Self::Write }
    }
}

/// A stored review of one operation.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Reviewed {
    pub fingerprint: String,
    pub access: String,
}

/// Why an operation is excluded.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase", tag = "kind", content = "detail")]
pub enum ExcludedBy {
    /// A team rule (its text).
    Team(String),
    /// The user's review.
    Review,
    /// Never reviewed – nothing is offered before the review (ADR 0034 rule).
    NotReviewed,
    /// Changed since the review – excluded until confirmed again.
    Changed,
}

impl ExcludedBy {
    pub fn text(&self) -> String {
        match self {
            Self::Team(rule) => format!("team rule {rule}"),
            Self::Review => "your review".into(),
            Self::NotReviewed => "not reviewed yet".into(),
            Self::Changed => "changed since your review".into(),
        }
    }
}

/// The state of an operation for the review and for the AI.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OpState {
    /// What the AI gets: None = excluded.
    pub access: Option<Access>,
    pub excluded_by: Option<ExcludedBy>,
    /// The choice shown in the review (the stored one, else the proposal).
    pub choice: Access,
    /// Never reviewed or changed since – waiting for the user.
    pub pending: bool,
    /// A team rule decides – the review cannot change it.
    pub locked: bool,
}

/// The state of every operation. `write_access` is the module's device switch: a confirmed Write operation without it
/// is not offered either (but it is no "Excluded" – the user may switch it on).
pub fn states(ops: &[Operation], team: &TeamRules, review: &BTreeMap<String, Reviewed>) -> Vec<OpState> {
    ops.iter()
        .map(|op| {
            if let Some(rule) = team.excludes(op) {
                return OpState {
                    access: None,
                    excluded_by: Some(ExcludedBy::Team(rule)),
                    choice: Access::Excluded,
                    pending: false,
                    locked: true,
                };
            }
            match review.get(&op.id) {
                Some(r) if r.fingerprint == op.fingerprint => {
                    let a = Access::parse(&r.access);
                    OpState {
                        access: (a != Access::Excluded).then_some(a),
                        excluded_by: (a == Access::Excluded).then_some(ExcludedBy::Review),
                        choice: a,
                        pending: false,
                        locked: false,
                    }
                }
                Some(r) => OpState {
                    access: None,
                    excluded_by: Some(ExcludedBy::Changed),
                    choice: Access::parse(&r.access),
                    pending: true,
                    locked: false,
                },
                None => OpState {
                    access: None,
                    excluded_by: Some(ExcludedBy::NotReviewed),
                    choice: Access::proposed(op),
                    pending: true,
                    locked: false,
                },
            }
        })
        .collect()
}

/// What the AI may use of an operation: Some(access) when visible.
pub fn offered(state: &OpState, write_access: bool) -> Option<Access> {
    match state.access? {
        Access::Write if !write_access => None,
        a => Some(a),
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;
    use crate::spec::parse;

    fn spec() -> crate::spec::ApiSpec {
        parse(crate::spec::tests::SHOP).unwrap()
    }

    #[test]
    fn rule_forms() {
        assert!(Rule::parse("tag:admin").is_ok());
        assert!(Rule::parse("DELETE /**").is_ok());
        assert!(Rule::parse("delete /invoices/*").is_ok());
        assert!(Rule::parse("/customers/{id}/payment-methods/**").is_ok());
        assert!(Rule::parse("listInvoices").is_ok());
        for bad in [
            "", "FETCH /x", "GET x", "a b c", "/a/**/b", "/a/x*", "/a/..", "tag:", "x\ny", "/a?b=1",
        ] {
            assert!(Rule::parse(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn rules_match_operations() {
        let s = spec();
        let team = TeamRules::parse(&["tag:admin".into(), "DELETE /**".into()], &[]).unwrap();
        let excluded: Vec<&str> = s
            .operations
            .iter()
            .filter(|o| team.excludes(o).is_some())
            .map(|o| o.id.as_str())
            .collect();
        assert_eq!(excluded, ["createKey", "deleteInvoice"]); // paths in key order (serde_json maps are sorted)
        let only = TeamRules::parse(&[], &["GET /invoices/**".into()]).unwrap();
        assert!(only.excludes(s.operation("createInvoice").unwrap()).is_some());
        assert!(only.excludes(s.operation("getInvoice").unwrap()).is_none());
        let typo = TeamRules::parse(&["exportAll".into()], &[]).unwrap();
        assert_eq!(typo.unused(&s.operations), ["exportAll"]);
        // a literal never covers a template variable
        let lit = Rule::parse("GET /invoices/42").unwrap();
        assert!(!names(&lit, s.operation("getInvoice").unwrap()));
        assert!(lit.matches_request("GET", &["invoices".into(), "42".into()]));
    }

    #[test]
    fn review_states() {
        let s = spec();
        let team = TeamRules::parse(&["tag:admin".into()], &[]).unwrap();
        let get = s.operation("getInvoice").unwrap();
        let mut review = BTreeMap::new();
        review.insert(
            "getInvoice".to_owned(),
            Reviewed {
                fingerprint: get.fingerprint.clone(),
                access: "read".into(),
            },
        );
        review.insert(
            "createInvoice".to_owned(),
            Reviewed {
                fingerprint: "old".into(),
                access: "write".into(),
            },
        );
        review.insert(
            "createKey".to_owned(),
            Reviewed {
                fingerprint: s.operation("createKey").unwrap().fingerprint.clone(),
                access: "read".into(),
            },
        );
        let st = states(&s.operations, &team, &review);
        let by = |id: &str| &st[s.operations.iter().position(|o| o.id == id).unwrap()];
        assert_eq!(by("getInvoice").access, Some(Access::Read));
        assert_eq!(by("createInvoice").excluded_by, Some(ExcludedBy::Changed));
        assert_eq!(by("listInvoices").excluded_by, Some(ExcludedBy::NotReviewed));
        assert_eq!(by("listInvoices").choice, Access::Read);
        // the team rule wins over the device review
        assert!(by("createKey").locked && by("createKey").access.is_none());
        assert_eq!(Access::parse("blocked"), Access::Excluded);
    }
}
