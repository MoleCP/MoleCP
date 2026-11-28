//! Own minimal YAML parser. Only the block-style subset used by connections.yaml /
//! glossary.yaml: lists, maps, scalars, comments, quoted strings and literal block scalars (`|`, `|-`) – no flow
//! style, anchors or folded scalars. Anything outside that subset is rejected rather than guessed (the files are
//! passed around between colleagues).

use std::collections::HashMap;
use std::fmt;

use crate::text::{lower, split_newlines, trim_blank};

/// Parsed YAML value.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Value {
    Scalar(String),
    List(Vec<Value>),
    Map(HashMap<String, Value>),
    Null,
}

impl Value {
    /// Map lookup; `None` for non-maps and missing keys.
    pub fn get(&self, key: &str) -> Option<&Value> {
        match self {
            Value::Map(m) => m.get(key),
            _ => None,
        }
    }

    pub fn as_str(&self) -> Option<&str> {
        match self {
            Value::Scalar(s) => Some(s),
            _ => None,
        }
    }

    pub fn as_string(&self) -> Option<String> {
        self.as_str().map(str::to_owned)
    }

    /// Integer scalar: optional sign, digits only (no whitespace, no `_`).
    pub fn as_int(&self) -> Option<i64> {
        self.as_str().and_then(|s| s.parse::<i64>().ok())
    }

    pub fn as_bool(&self) -> Option<bool> {
        match self.as_str()?.to_lowercase().as_str() {
            "yes" | "true" | "on" => Some(true),
            "no" | "false" | "off" => Some(false),
            _ => None,
        }
    }

    pub fn as_list(&self) -> Option<&[Value]> {
        match self {
            Value::List(l) => Some(l),
            _ => None,
        }
    }

    pub fn is_map(&self) -> bool {
        matches!(self, Value::Map(_))
    }
}

/// Parse error with the 1-based line number.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct YamlError {
    pub line: usize,
    pub message: String,
}

impl fmt::Display for YamlError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "YAML error on line {}: {}", self.line, self.message)
    }
}

impl std::error::Error for YamlError {}

#[derive(Debug, Clone)]
struct Line {
    indent: usize,
    text: String,
    number: usize,
    /// Content of a literal block scalar (`key: |`), read verbatim from the following lines.
    block: Option<String>,
}

/// Parses a YAML document of the supported subset.
pub fn parse(source: &str) -> Result<Value, YamlError> {
    let raws = split_newlines(source);
    let mut lines: Vec<Line> = Vec::new();
    let mut index = 0;
    while index < raws.len() {
        let raw = raws[index];
        let stripped = strip_comment(raw);
        let trimmed = trim_blank(&stripped);
        index += 1;
        if trimmed.is_empty() || trimmed == "---" || trimmed == "..." {
            continue;
        }
        let leading: String = stripped.chars().take_while(|c| *c == ' ' || *c == '\t').collect();
        if leading.contains('\t') {
            return Err(YamlError {
                line: index,
                message: "Tabs are not allowed for indentation".into(),
            });
        }
        let indent = leading.chars().count();
        let mut line = Line {
            indent,
            text: trimmed.to_owned(),
            number: index,
            block: None,
        };
        if let Some(chomp) = block_indicator(trimmed) {
            // Block lines are taken as they are (no comment stripping): SQL may contain "#" or "--"
            let (block, next) = read_block(&raws, index, indent);
            line.block = Some(if chomp == "-" { block } else { block + "\n" });
            index = next;
        }
        lines.push(line);
    }
    let Some(first_indent) = lines.first().map(|l| l.indent) else {
        return Ok(Value::Null);
    };
    let mut parser = Parser { lines, i: 0 };
    let value = parser.parse_block(first_indent)?;
    if parser.i < parser.lines.len() {
        return Err(YamlError {
            line: parser.lines[parser.i].number,
            message: "Unexpected indentation".into(),
        });
    }
    Ok(value)
}

/// `key: |` / `key: |-` → the chomping indicator ("" or "-"); `None` if the line starts no block scalar.
fn block_indicator(text: &str) -> Option<&'static str> {
    for (suffix, chomp) in [(": |", ""), (": |-", "-"), (": |+", "")] {
        if text.ends_with(suffix) {
            return Some(chomp);
        }
    }
    None
}

/// Lines indented deeper than the key (and empty lines between them), without the common indentation.
/// Trailing empty lines are not part of the content.
fn read_block(raws: &[&str], start: usize, parent_indent: usize) -> (String, usize) {
    let mut index = start;
    let mut indent: Option<usize> = None;
    let mut content: Vec<String> = Vec::new();
    while index < raws.len() {
        let raw = raws[index];
        if trim_blank(raw).is_empty() {
            content.push(String::new());
            index += 1;
            continue;
        }
        let leading = raw.chars().take_while(|c| *c == ' ').count();
        if leading <= parent_indent || indent.is_some_and(|i| leading < i) {
            break;
        }
        let common = *indent.get_or_insert(leading);
        content.push(raw.chars().skip(common).collect());
        index += 1;
    }
    while content.last().is_some_and(String::is_empty) {
        content.pop();
        index -= 1;
    }
    (content.join("\n"), index)
}

/// Removes `# comment` parts that are not inside quotes.
fn strip_comment(line: &str) -> String {
    let mut quote: Option<char> = None;
    let mut previous = ' ';
    let mut result = String::with_capacity(line.len());
    for ch in line.chars() {
        if let Some(q) = quote {
            if ch == q {
                quote = None;
            }
        } else if ch == '"' || ch == '\'' {
            quote = Some(ch);
        } else if ch == '#' && previous.is_whitespace() {
            break;
        }
        result.push(ch);
        previous = ch;
    }
    result
}

/// Removes one pair of matching surrounding quotes.
pub(crate) fn unquote(s: &str) -> String {
    let t = trim_blank(s);
    let mut chars = t.chars();
    if t.chars().count() >= 2
        && let (Some(f), Some(l)) = (chars.next(), chars.next_back())
        && f == l
        && (f == '"' || f == '\'')
    {
        return chars.as_str().to_owned();
    }
    t.to_owned()
}

/// Splits `key: value` (or `key:`) – `None` if the text is not a mapping entry.
fn split_key(text: &str) -> Option<(String, String)> {
    let mut quote: Option<char> = None;
    let mut iter = text.char_indices().peekable();
    while let Some((idx, ch)) = iter.next() {
        if let Some(q) = quote {
            if ch == q {
                quote = None;
            }
        } else if ch == '"' || ch == '\'' {
            quote = Some(ch);
        } else if ch == ':' {
            let next = iter.peek().map(|(_, c)| *c);
            if next.is_none() || next == Some(' ') {
                let key = unquote(&text[..idx]);
                let value = if next.is_none() {
                    String::new()
                } else {
                    trim_blank(&text[idx + 1..]).to_owned()
                };
                return if key.is_empty() { None } else { Some((key, value)) };
            }
        }
    }
    None
}

fn is_list_item(text: &str) -> bool {
    text == "-" || text.starts_with("- ")
}

struct Parser {
    lines: Vec<Line>,
    i: usize,
}

impl Parser {
    fn parse_block(&mut self, indent: usize) -> Result<Value, YamlError> {
        if is_list_item(&self.lines[self.i].text) {
            self.parse_list(indent)
        } else {
            self.parse_map(indent)
        }
    }

    fn parse_list(&mut self, indent: usize) -> Result<Value, YamlError> {
        let mut items = Vec::new();
        while self.i < self.lines.len() && self.lines[self.i].indent == indent && is_list_item(&self.lines[self.i].text)
        {
            let line = self.lines[self.i].clone();
            let rest = trim_blank(line.text.strip_prefix('-').unwrap_or(&line.text)).to_owned();
            if rest.is_empty() {
                self.i += 1;
                if self.i < self.lines.len() && self.lines[self.i].indent > indent {
                    let child = self.lines[self.i].indent;
                    items.push(self.parse_block(child)?);
                } else {
                    items.push(Value::Null);
                }
            } else if is_list_item(&rest) || split_key(&rest).is_some() {
                // Inline content after "- " starts a nested block at the column of that content.
                let new_indent = indent + (line.text.chars().count() - rest.chars().count());
                self.lines[self.i] = Line {
                    indent: new_indent,
                    text: rest,
                    number: line.number,
                    block: line.block,
                };
                items.push(self.parse_block(new_indent)?);
            } else {
                items.push(Value::Scalar(unquote(&rest)));
                self.i += 1;
            }
        }
        if self.i < self.lines.len() && self.lines[self.i].indent > indent {
            return Err(YamlError {
                line: self.lines[self.i].number,
                message: "Unexpected indentation".into(),
            });
        }
        Ok(Value::List(items))
    }

    fn parse_map(&mut self, indent: usize) -> Result<Value, YamlError> {
        let mut dict = HashMap::new();
        while self.i < self.lines.len()
            && self.lines[self.i].indent == indent
            && !is_list_item(&self.lines[self.i].text)
        {
            let line = self.lines[self.i].clone();
            let Some((key, value)) = split_key(&line.text) else {
                return Err(YamlError {
                    line: line.number,
                    message: "Expected 'key: value'".into(),
                });
            };
            self.i += 1;
            let parsed = if let Some(block) = line.block {
                Value::Scalar(block)
            } else if !value.is_empty() {
                Value::Scalar(unquote(&value))
            } else if self.i < self.lines.len() && self.lines[self.i].indent > indent {
                let child = self.lines[self.i].indent;
                self.parse_block(child)?
            } else if self.i < self.lines.len()
                && self.lines[self.i].indent == indent
                && is_list_item(&self.lines[self.i].text)
            {
                self.parse_list(indent)?
            } else {
                Value::Null
            };
            dict.insert(key, parsed);
        }
        if self.i < self.lines.len() && self.lines[self.i].indent > indent {
            return Err(YamlError {
                line: self.lines[self.i].number,
                message: "Unexpected indentation".into(),
            });
        }
        Ok(Value::Map(dict))
    }
}

/// Quotes values the block-style parser would otherwise misread.
pub fn quote(value: &str) -> String {
    const SPECIAL: &str = "[]{}&*!|>'\"%@`,?-:#";
    let needs_quotes = value.is_empty()
        || value.contains(": ")
        || value.contains(" #")
        || value.ends_with(':')
        || value.chars().next().is_some_and(|c| SPECIAL.contains(c) && c != '/')
        || value != trim_blank(value)
        || ["yes", "no", "true", "false", "on", "off", "null", "~"].contains(&lower(value).as_str());
    if needs_quotes {
        format!("\"{}\"", value.replace('"', "'"))
    } else {
        value.to_owned()
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn nested_list_and_map() {
        let v = parse("---\n- name: a b # c\n  forwards:\n    - port: 1\n      target: \"/x # y\"\n").unwrap();
        let item = &v.as_list().unwrap()[0];
        assert_eq!(item.get("name").unwrap().as_str(), Some("a b"));
        let f = &item.get("forwards").unwrap().as_list().unwrap()[0];
        assert_eq!(f.get("port").unwrap().as_int(), Some(1));
        assert_eq!(f.get("target").unwrap().as_str(), Some("/x # y"));
    }

    #[test]
    fn literal_block_keeps_comments() {
        let v = parse("example: |\n  SELECT 1 # x\n  -- y\n\nnext: 2\n").unwrap();
        assert_eq!(v.get("example").unwrap().as_str(), Some("SELECT 1 # x\n-- y\n"));
        let v = parse("example: |-\n  a\n").unwrap();
        assert_eq!(v.get("example").unwrap().as_str(), Some("a"));
    }

    #[test]
    fn errors() {
        assert_eq!(parse("a: 1\n\tb: 2\n").unwrap_err().line, 2);
        assert!(parse("- a\n  b\n").is_err());
    }
}
