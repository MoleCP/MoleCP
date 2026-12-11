//! API descriptions as JSON values (ADR 0060): JSON is read by `serde_json`, YAML by `saphyr-parser`'s event stream
//! and turned into a `serde_json::Value` here. A description comes from a chat or a foreign server – untrusted – so the
//! builder enforces limits the parser does not have: nesting depth, total nodes and alias expansions (a "billion
//! laughs" file expands a few lines into gigabytes). MoleCP's own files keep `molecp_core::yaml` (block style only);
//! `OpenAPI` files use flow style, anchors and multi-line scalars.

use std::collections::HashMap;

use saphyr_parser::{Event, Parser, ScalarStyle};
use serde_json::{Map, Number, Value};

/// Largest description file read (bytes).
pub const MAX_BYTES: usize = 20 * 1024 * 1024;
/// Deepest nesting of maps/lists.
pub const MAX_DEPTH: usize = 128;
/// Most values in the whole document, alias expansions included.
pub const MAX_NODES: usize = 2_000_000;
/// Most alias uses (`*name`).
pub const MAX_ALIASES: usize = 1_000;

/// Reads a description: JSON when it starts with `{`, else YAML (one document).
pub fn parse_document(text: &str) -> Result<Value, String> {
    if text.len() > MAX_BYTES {
        return Err(format!("The description is larger than {} MB", MAX_BYTES / 1024 / 1024));
    }
    let trimmed = text.trim_start_matches('\u{feff}').trim_start();
    if trimmed.starts_with('{') {
        let value: Value = serde_json::from_str(trimmed).map_err(|e| format!("Invalid JSON: {e}"))?;
        check_depth(&value, 0)?;
        return Ok(value);
    }
    parse_yaml(trimmed)
}

fn check_depth(value: &Value, depth: usize) -> Result<(), String> {
    if depth > MAX_DEPTH {
        return Err("The description is nested too deeply".into());
    }
    match value {
        Value::Array(items) => items.iter().try_for_each(|v| check_depth(v, depth + 1)),
        Value::Object(map) => map.values().try_for_each(|v| check_depth(v, depth + 1)),
        _ => Ok(()),
    }
}

enum Frame {
    Seq(Vec<Value>, usize),
    Map(Map<String, Value>, Option<String>, usize),
}

struct Builder {
    stack: Vec<Frame>,
    anchors: HashMap<usize, Value>,
    nodes: usize,
    aliases: usize,
    root: Option<Value>,
}

impl Builder {
    fn count(&mut self, n: usize) -> Result<(), String> {
        self.nodes += n;
        if self.nodes > MAX_NODES {
            return Err("The description has too many values (alias expansion?)".into());
        }
        Ok(())
    }

    /// Puts a finished value into the frame above (or makes it the root).
    fn push(&mut self, value: Value, anchor: usize) -> Result<(), String> {
        if anchor > 0 {
            self.anchors.insert(anchor, value.clone());
        }
        match self.stack.last_mut() {
            None => {
                if self.root.is_none() {
                    self.root = Some(value);
                }
            }
            Some(Frame::Seq(items, _)) => items.push(value),
            Some(Frame::Map(map, key, _)) => match key.take() {
                None => *key = Some(key_text(&value)?),
                Some(k) if k == "<<" => merge(map, value),
                Some(k) => {
                    map.insert(k, value);
                }
            },
        }
        Ok(())
    }
}

/// YAML merge keys (`<<: *base`): entries of the merged map(s) that the map does not have itself.
fn merge(map: &mut Map<String, Value>, value: Value) {
    let sources = match value {
        Value::Object(m) => vec![m],
        Value::Array(items) => items
            .into_iter()
            .filter_map(|v| match v {
                Value::Object(m) => Some(m),
                _ => None,
            })
            .collect(),
        _ => Vec::new(),
    };
    for source in sources {
        for (k, v) in source {
            map.entry(k).or_insert(v);
        }
    }
}

fn key_text(value: &Value) -> Result<String, String> {
    match value {
        Value::String(s) => Ok(s.clone()),
        Value::Number(n) => Ok(n.to_string()),
        Value::Bool(b) => Ok(b.to_string()),
        Value::Null => Ok("null".into()),
        _ => Err("A map key is not a plain value".into()),
    }
}

fn nodes_in(value: &Value) -> usize {
    match value {
        Value::Array(items) => 1 + items.iter().map(nodes_in).sum::<usize>(),
        Value::Object(map) => 1 + map.values().map(nodes_in).sum::<usize>(),
        _ => 1,
    }
}

/// Core-schema typing of a plain scalar (quoted scalars stay strings).
fn scalar(text: &str, style: ScalarStyle) -> Value {
    if style != ScalarStyle::Plain {
        return Value::String(text.to_owned());
    }
    match text {
        "" | "~" | "null" | "Null" | "NULL" => return Value::Null,
        "true" | "True" | "TRUE" => return Value::Bool(true),
        "false" | "False" | "FALSE" => return Value::Bool(false),
        _ => {}
    }
    let digits = text.strip_prefix(['-', '+']).unwrap_or(text);
    if !digits.is_empty()
        && digits.bytes().all(|b| b.is_ascii_digit())
        && let Ok(n) = text.parse::<i64>()
    {
        return Value::Number(n.into());
    }
    let looks_float = digits.bytes().any(|b| b.is_ascii_digit())
        && digits
            .bytes()
            .all(|b| b.is_ascii_digit() || matches!(b, b'.' | b'e' | b'E' | b'-' | b'+'));
    if looks_float && let Some(n) = text.parse::<f64>().ok().and_then(Number::from_f64) {
        return Value::Number(n);
    }
    Value::String(text.to_owned())
}

fn parse_yaml(text: &str) -> Result<Value, String> {
    let mut b = Builder {
        stack: Vec::new(),
        anchors: HashMap::new(),
        nodes: 0,
        aliases: 0,
        root: None,
    };
    for item in Parser::new_from_str(text) {
        let (event, span) = item.map_err(|e| format!("Invalid YAML (line {}): {}", e.marker().line(), e.info()))?;
        match event {
            Event::Nothing | Event::StreamStart | Event::StreamEnd | Event::DocumentStart(_) => {}
            Event::DocumentEnd => {
                if b.root.is_some() {
                    break;
                }
            }
            Event::Scalar(value, style, anchor, _) => {
                b.count(1)?;
                b.push(scalar(&value, style), anchor)?;
            }
            Event::Alias(id) => {
                b.aliases += 1;
                if b.aliases > MAX_ALIASES {
                    return Err("The description uses too many aliases".into());
                }
                let value = b
                    .anchors
                    .get(&id)
                    .cloned()
                    .ok_or_else(|| format!("Unknown alias (line {})", span.start.line()))?;
                b.count(nodes_in(&value))?;
                b.push(value, 0)?;
            }
            Event::SequenceStart(anchor, _) | Event::MappingStart(anchor, _) => {
                if b.stack.len() >= MAX_DEPTH {
                    return Err("The description is nested too deeply".into());
                }
                b.count(1)?;
                b.stack.push(if matches!(event, Event::SequenceStart(..)) {
                    Frame::Seq(Vec::new(), anchor)
                } else {
                    Frame::Map(Map::new(), None, anchor)
                });
            }
            Event::SequenceEnd | Event::MappingEnd => {
                let (value, anchor) = match b.stack.pop() {
                    Some(Frame::Seq(items, a)) => (Value::Array(items), a),
                    Some(Frame::Map(map, _, a)) => (Value::Object(map), a),
                    None => return Err("Invalid YAML structure".into()),
                };
                b.push(value, anchor)?;
            }
        }
    }
    b.root.ok_or_else(|| "The description is empty".into())
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;
    use serde_json::json;
    use std::fmt::Write as _;

    #[test]
    fn yaml_and_json() {
        let y = parse_document("openapi: 3.1.0\ninfo: {title: Shop, version: '1.0'}\nn: 12\nf: 1.5\nb: yes\nz: ~\n")
            .unwrap();
        assert_eq!(
            y,
            json!({"openapi": "3.1.0", "info": {"title": "Shop", "version": "1.0"}, "n": 12, "f": 1.5, "b": "yes", "z": null})
        );
        assert_eq!(parse_document("{\"a\": [1, 2]}").unwrap(), json!({"a": [1, 2]}));
    }

    #[test]
    fn anchors_and_merge() {
        let y = parse_document("base: &b {x: 1, y: 2}\nuse:\n  <<: *b\n  y: 3\n").unwrap();
        assert_eq!(y["use"], json!({"x": 1, "y": 3}));
    }

    #[test]
    fn alias_bomb_is_refused() {
        let mut doc = String::from("a: &a [x, x, x, x, x, x, x, x, x, x]\n");
        let mut prev = 'a';
        for name in ['b', 'c', 'd', 'e', 'f', 'g', 'h'] {
            let ten = vec![format!("*{prev}"); 10].join(", ");
            let _ = writeln!(doc, "{name}: &{name} [{ten}]");
            prev = name;
        }
        assert!(parse_document(&doc).is_err());
    }

    #[test]
    fn deep_nesting_is_refused() {
        let doc = "[".repeat(MAX_DEPTH + 5) + &"]".repeat(MAX_DEPTH + 5);
        assert!(parse_document(&doc).is_err());
        let json = format!("{{\"a\":{}{}}}", "[".repeat(MAX_DEPTH + 5), "]".repeat(MAX_DEPTH + 5));
        assert!(parse_document(&json).is_err());
    }
}
