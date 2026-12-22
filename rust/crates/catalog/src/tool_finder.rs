//! `find_tools` / `call_tool` (ADR 0069 addendum 2026-12-22), pure part: the way to tools that were added after an
//! assistant read its tool list. A new remote MCP server, API or log source changes `tools/list`, and MoleCP announces
//! that – but Claude Desktop never lists again, and a running session then does not know the new tools. These two are
//! listed always: one names every tool offered now (with its input schema), the other calls it by name.
//!
//! `call_tool` is only another spelling of the call: `molecp_data::mcp_stdio` unwraps it first, so review, approval
//! dialogs, limits and the activity log see the tool itself.

use std::fmt::Write as _;

use serde_json::{Value, json};

/// Names the tools offered now.
pub const FIND: &str = "find_tools";
/// Calls one of them by name.
pub const CALL: &str = "call_tool";

/// Tools shown with description and input schema; more matches are only named.
const DETAILED: usize = 10;
/// Characters of a description in the detailed / the short list.
const DESCRIPTION_CHARS: usize = 1500;
const SHORT_CHARS: usize = 120;

pub fn tools() -> Vec<Value> {
    vec![
        json!({
            "name": FIND,
            "description": "Lists the tools MoleCP offers right now with their input schemas – above all those of \
                remote MCP servers, APIs, logs and files the user set up after this session started, which may be \
                missing in your tool list. Call it when the user mentions an MCP server, API or tool you do not know, \
                before saying that it does not exist; then use call_tool. It also names MCP servers that still wait \
                for the user's review.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "keywords": {"type": "string", "description": "Name of the server or tool, or words from the \
                        task (optional – without them every tool is named)"},
                },
            },
            "annotations": {"readOnlyHint": true},
        }),
        json!({
            "name": CALL,
            "description": "Calls a MoleCP tool by its name from find_tools – for tools that are missing in your own \
                tool list (call the others directly). Checked exactly like a direct call: the user confirms tools that \
                write and tunnels that have to be opened.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "tool": {"type": "string", "description": "Tool name from find_tools, e.g. infra__docs__search"},
                    "arguments": {"type": "object", "description": "The tool's arguments (its input schema)"},
                },
                "required": ["tool"],
            },
            "annotations": {"readOnlyHint": false, "openWorldHint": true},
        }),
    ]
}

/// The call inside a `call_tool` request.
pub fn parse_call(arguments: &Value) -> Result<(String, Value), String> {
    let tool = arguments
        .get("tool")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|t| !t.is_empty())
        .ok_or("`tool` is missing – find_tools names the tools")?;
    if tool == CALL {
        return Err(format!("{CALL} cannot call itself"));
    }
    match arguments.get("arguments") {
        None | Some(Value::Null) => Ok((tool.to_owned(), json!({}))),
        Some(a @ Value::Object(_)) => Ok((tool.to_owned(), a.clone())),
        Some(_) => Err("`arguments` must be an object".to_owned()),
    }
}

fn field<'a>(tool: &'a Value, key: &str) -> &'a str {
    tool.get(key).and_then(Value::as_str).unwrap_or_default()
}

fn cut(text: &str, max: usize) -> String {
    match text.char_indices().nth(max) {
        Some((index, _)) => format!("{}…", &text[..index]),
        None => text.to_owned(),
    }
}

fn words(keywords: &str) -> Vec<String> {
    keywords
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| w.chars().count() >= 2)
        .map(str::to_lowercase)
        .collect()
}

/// Tools matching the words, those with the most words first (list order otherwise). No words = all.
fn ranked<'a>(words: &[String], offered: &'a [Value]) -> Vec<&'a Value> {
    if words.is_empty() {
        return offered.iter().collect();
    }
    let mut hits: Vec<(usize, &Value)> = offered
        .iter()
        .filter_map(|t| {
            let hay = format!("{} {}", field(t, "name"), field(t, "description")).to_lowercase();
            let count = words.iter().filter(|w| hay.contains(w.as_str())).count();
            (count > 0).then_some((count, t))
        })
        .collect();
    hits.sort_by_key(|(count, _)| std::cmp::Reverse(*count));
    hits.into_iter().map(|(_, t)| t).collect()
}

/// The `find_tools` answer. `offered`: the tools beyond the built-in ones as `tools/list` has them; `waiting`: remote
/// MCP servers with tools the user has not released, one line each.
pub fn find_text(keywords: &str, offered: &[Value], waiting: &[String]) -> String {
    let mut text = String::new();
    let words = words(keywords);
    let mut hits = ranked(&words, offered);
    let matched = !words.is_empty() && !hits.is_empty();
    if offered.is_empty() {
        text.push_str("No further tools: no remote MCP server, API, log or file source offers any right now.");
    } else if hits.is_empty() {
        let _ = write!(text, "No tool matches “{}”. All tools offered now:", keywords.trim());
        hits = offered.iter().collect();
    } else {
        let _ = write!(
            text,
            "{} tool(s) – call one that is missing in your tool list with {CALL} {{\"tool\": name, \"arguments\": {{…}}}}:",
            hits.len()
        );
    }
    // a long list without a hint what is wanted stays short: names only, the schemas follow with keywords
    let detailed = if hits.len() <= DETAILED || matched { DETAILED } else { 0 };
    for (index, tool) in hits.iter().enumerate() {
        let (name, description) = (field(tool, "name"), field(tool, "description"));
        if index < detailed {
            let schema = tool.get("inputSchema").map(Value::to_string).unwrap_or_default();
            let _ = write!(
                text,
                "\n\n- {name}: {}\n  input schema: {schema}",
                cut(description, DESCRIPTION_CHARS)
            );
        } else {
            let first = description.lines().next().unwrap_or_default();
            let _ = write!(text, "\n- {name}: {}", cut(first, SHORT_CHARS));
        }
    }
    if hits.len() > detailed {
        let _ = write!(
            text,
            "\n\nInput schemas of the tools without one: {FIND} with the tool's name as keywords."
        );
    }
    if !waiting.is_empty() {
        text.push_str(
            "\n\nRemote MCP servers with tools you cannot use yet – tell the user (MoleCP → AI Assistants → Sources → \
             Remote Servers):",
        );
        for line in waiting {
            let _ = write!(text, "\n- {line}");
        }
    }
    text
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    fn tool(name: &str, description: &str) -> Value {
        json!({"name": name, "description": description, "inputSchema": {"type": "object", "title": name}})
    }

    #[test]
    fn call_is_unwrapped() {
        let call = parse_call(&json!({"tool": " infra__docs__search ", "arguments": {"q": "x"}})).unwrap();
        assert_eq!(call, ("infra__docs__search".to_owned(), json!({"q": "x"})));
        assert_eq!(parse_call(&json!({"tool": "find_data"})).unwrap().1, json!({}));
        for bad in [
            json!({}),
            json!({"tool": " "}),
            json!({"tool": CALL}),
            json!({"tool": "query", "arguments": "x"}),
        ] {
            assert!(parse_call(&bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn finds_by_words_best_first() {
        let list = [
            tool("infra__docs__list", "[infra · docs] Lists pages"),
            tool("infra__docs__search", "[infra · docs] Searches pages"),
            tool("search_logs", "Lines of a server log"),
        ];
        let text = find_text("docs search", &list, &[]);
        assert!(text.starts_with("3 tool(s)"), "{text}");
        assert!(text.find("infra__docs__search").unwrap() < text.find("infra__docs__list").unwrap());
        assert!(text.contains("input schema: {"));
        let none = find_text(
            "billing",
            &list,
            &["shop · erp: 3 tools wait for the user's review".to_owned()],
        );
        assert!(none.starts_with("No tool matches “billing”") && none.contains("infra__docs__list"));
        assert!(none.contains("shop · erp: 3 tools"));
        assert!(find_text("", &[], &[]).starts_with("No further tools"));
    }

    #[test]
    fn a_long_list_stays_short() {
        let list: Vec<Value> = (0..40).map(|i| tool(&format!("a__b__t{i}"), "Ünicode text")).collect();
        let text = find_text("", &list, &[]);
        assert!(!text.contains("input schema: {") && text.contains("a__b__t39"));
        assert_eq!(
            find_text("b", &list, &[]).matches("input schema: {").count(),
            0,
            "one letter is no keyword"
        );
        assert_eq!(find_text("t39", &list, &[]).matches("input schema: {").count(), 1);
    }
}
