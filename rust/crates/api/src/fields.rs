//! Field rules of API modules (ADR 0083, `exclude-fields`): fields AI assistants never read. They are taken out of the
//! parsed answer (documented or not, at any depth), out of `api_describe`, and a request that names one is refused – a
//! filter or a sort on a hidden field reveals its values.
//!
//! An answer that is not JSON cannot be checked and is not passed on while rules exist.

use molecp_core::data_rule::FieldRule;
use serde_json::{Map, Value};

/// The parsed rules of one module.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Fields(Vec<FieldRule>);

impl Fields {
    /// `Err` = a rule that cannot be read – never treated as "no rule".
    pub fn parse<'a>(rules: impl IntoIterator<Item = &'a String>) -> Result<Self, String> {
        rules
            .into_iter()
            .map(|r| FieldRule::parse(r))
            .collect::<Result<_, _>>()
            .map(Self)
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    fn covers(&self, path: &[String]) -> bool {
        self.0.iter().any(|r| r.matches(path))
    }

    /// The rule that covers a field of the description or an answer (the field list in the UI).
    pub fn rule_for(&self, path: &[String]) -> Option<&str> {
        self.0.iter().find(|r| r.matches(path)).map(FieldRule::text)
    }

    /// Removes the excluded fields from an answer; `Ok` = the text to pass on and how many were removed.
    pub fn strip(&self, body: &str) -> Result<(String, usize), String> {
        if self.is_empty() || body.trim().is_empty() {
            return Ok((body.to_owned(), 0));
        }
        let mut value: Value = serde_json::from_str(body).map_err(|_| {
            "The answer is not JSON and cannot be checked – it is not available to AI assistants.".to_owned()
        })?;
        let removed = self.remove(&mut value, &mut Vec::new());
        Ok((value.to_string(), removed))
    }

    fn remove(&self, value: &mut Value, path: &mut Vec<String>) -> usize {
        match value {
            Value::Array(items) => items.iter_mut().map(|v| self.remove(v, path)).sum(),
            Value::Object(map) => {
                let mut removed = 0;
                let keys: Vec<String> = map.keys().cloned().collect();
                for key in keys {
                    path.push(key);
                    let key = &path[path.len() - 1];
                    if self.covers(path) {
                        map.remove(key);
                        removed += 1;
                    } else if let Some(v) = map.get_mut(key) {
                        removed += self.remove(v, path);
                    }
                    path.pop();
                }
                removed
            }
            _ => 0,
        }
    }

    /// Removes the excluded fields from an expanded schema (`properties` at any depth).
    pub fn strip_schema(&self, schema: &mut Value) {
        if !self.is_empty() {
            self.schema(schema, &mut Vec::new());
        }
    }

    fn schema(&self, value: &mut Value, path: &mut Vec<String>) {
        match value {
            Value::Array(items) => items.iter_mut().for_each(|v| self.schema(v, path)),
            Value::Object(map) => {
                let mut hidden = Vec::new();
                if let Some(Value::Object(properties)) = map.get_mut("properties") {
                    let keys: Vec<String> = properties.keys().cloned().collect();
                    for key in keys {
                        path.push(key.clone());
                        if self.covers(path) {
                            properties.remove(&key);
                            hidden.push(key);
                        } else if let Some(v) = properties.get_mut(&key) {
                            self.schema(v, path);
                        }
                        path.pop();
                    }
                }
                if let Some(Value::Array(required)) = map.get_mut("required") {
                    required.retain(|r| r.as_str().is_none_or(|r| !hidden.iter().any(|h| h == r)));
                }
                for (key, v) in map.iter_mut() {
                    if key != "properties" && key != "required" {
                        self.schema(v, path);
                    }
                }
            }
            _ => {}
        }
    }

    /// Does a parameter carry an excluded field's name?
    pub fn names(&self, parameter: &str) -> bool {
        self.0.iter().any(|r| r.names(parameter))
    }

    /// The excluded field a request asks for – as a parameter or body key, or as a word of a value (`sort=iban`,
    /// `$filter=iban eq …`, a GraphQL query).
    pub fn in_request(&self, params: &Map<String, Value>, body: Option<&Value>) -> Option<String> {
        if self.is_empty() {
            return None;
        }
        params
            .iter()
            .find_map(|(k, v)| {
                if self.names(k) {
                    Some(k.clone())
                } else {
                    self.in_value(v)
                }
            })
            .or_else(|| body.and_then(|b| self.in_value(b)))
    }

    fn in_value(&self, value: &Value) -> Option<String> {
        match value {
            Value::Array(items) => items.iter().find_map(|v| self.in_value(v)),
            Value::Object(map) => map.iter().find_map(|(k, v)| {
                if self.names(k) {
                    Some(k.clone())
                } else {
                    self.in_value(v)
                }
            }),
            Value::String(text) => text
                .split(|c: char| !(c.is_alphanumeric() || c == '_' || c == '-'))
                .map(|word| word.trim_matches('-'))
                .find(|word| !word.is_empty() && self.names(word))
                .map(str::to_owned),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;
    use serde_json::json;

    fn fields(rules: &[&str]) -> Fields {
        Fields::parse(&rules.iter().map(|r| (*r).to_owned()).collect::<Vec<_>>()).unwrap()
    }

    #[test]
    fn answers() {
        let f = fields(&["iban", "customer.name"]);
        let body = json!({"id": 1, "IBAN": "x", "customer": {"name": "a", "plan": "plus", "bank": [{"iban": "y", "n": 1}]}, "name": "shop"});
        let (text, removed) = f.strip(&body.to_string()).unwrap();
        assert_eq!(removed, 3);
        assert_eq!(
            serde_json::from_str::<Value>(&text).unwrap(),
            json!({"id": 1, "customer": {"plan": "plus", "bank": [{"n": 1}]}, "name": "shop"})
        );
        assert!(f.strip("<html>DE12</html>").is_err());
        assert_eq!(f.strip("").unwrap(), (String::new(), 0));
        assert_eq!(fields(&[]).strip("<p>").unwrap().0, "<p>");
    }

    #[test]
    fn requests() {
        let f = fields(&["iban", "customer.name"]);
        let refused = |params: Value, body: Value| {
            f.in_request(params.as_object().unwrap(), Some(&body).filter(|b| !b.is_null()))
                .is_some()
        };
        for params in [
            json!({"iban": "DE"}),
            json!({"filter[iban]": "DE"}),
            json!({"sort": "-iban"}),
            json!({"q": "iban eq 'DE'"}),
            json!({"fields": ["id", "IBAN"]}),
        ] {
            assert!(refused(params.clone(), Value::Null), "{params}");
        }
        assert!(refused(json!({}), json!({"query": "{ invoices { x: iban } }"})));
        assert!(refused(json!({}), json!({"where": {"iban": {"startsWith": "DE"}}})));
        assert!(!refused(
            json!({"id": 4711, "sort": "created"}),
            json!({"plan": "plus"})
        ));
    }

    #[test]
    fn schemas() {
        let f = fields(&["customer.name", "iban"]);
        let mut schema = json!({"type": "object", "required": ["id", "iban"], "properties": {
            "id": {}, "iban": {}, "customer": {"allOf": [{"properties": {"name": {}, "plan": {}}}]}, "name": {}}});
        f.strip_schema(&mut schema);
        assert_eq!(schema["required"], json!(["id"]));
        assert!(schema["properties"].get("iban").is_none() && schema["properties"].get("name").is_some());
        assert_eq!(
            schema["properties"]["customer"]["allOf"][0]["properties"],
            json!({"plan": {}})
        );
    }
}
