//! Value viewer formats (JSON/XML pretty printing, hex) – checked by the self-test
//! (`value:`).

use std::fmt::Write as _;

use crate::text::trim_ws_nl;
use crate::xml;

/// How the value viewer shows a value.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ValueFormat {
    Text,
    Json,
    Xml,
    Hex,
}

impl ValueFormat {
    pub fn id(self) -> &'static str {
        match self {
            Self::Text => "text",
            Self::Json => "json",
            Self::Xml => "xml",
            Self::Hex => "hex",
        }
    }

    pub fn title(self) -> &'static str {
        match self {
            Self::Text => "Original",
            Self::Json => "JSON (formatted)",
            Self::Xml => "XML (formatted)",
            Self::Hex => "Hex",
        }
    }
}

/// Formats that make sense for the value (Original and Hex always); the first is the default view.
pub fn formats(value: &str) -> Vec<ValueFormat> {
    let mut formats = Vec::new();
    if pretty_json(value).is_some() {
        formats.push(ValueFormat::Json);
    }
    if pretty_xml(value).is_some() {
        formats.push(ValueFormat::Xml);
    }
    formats.extend([ValueFormat::Text, ValueFormat::Hex]);
    formats
}

pub fn render(value: &str, format: ValueFormat) -> String {
    match format {
        ValueFormat::Text => value.to_owned(),
        ValueFormat::Json => pretty_json(value).unwrap_or_else(|| value.to_owned()),
        ValueFormat::Xml => pretty_xml(value).unwrap_or_else(|| value.to_owned()),
        ValueFormat::Hex => hex_dump(value, DEFAULT_HEX_LIMIT),
    }
}

/// Re-indents a JSON object/array (2 spaces). Keeps key order and string contents exactly – only whitespace
/// outside strings changes (a JSON parser + writer would reorder keys and re-escape). `None` = no JSON object/array.
pub fn pretty_json(value: &str) -> Option<String> {
    let trimmed = trim_ws_nl(value);
    if !(trimmed.starts_with('{') || trimmed.starts_with('[')) {
        return None;
    }
    serde_json::from_str::<serde_json::Value>(trimmed).ok()?;
    let chars: Vec<char> = trimmed.chars().collect();
    let mut out = String::new();
    let mut indent = 0usize;
    let mut in_string = false;
    let mut escaped = false;
    let newline = |out: &mut String, indent: usize| {
        out.push('\n');
        out.push_str(&"  ".repeat(indent));
    };
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        if in_string {
            out.push(c);
            if escaped {
                escaped = false;
            } else if c == '\\' {
                escaped = true;
            } else if c == '"' {
                in_string = false;
            }
            i += 1;
            continue;
        }
        match c {
            '"' => {
                in_string = true;
                out.push(c);
            }
            '{' | '[' => {
                // empty container stays on one line
                let mut j = i + 1;
                while j < chars.len() && chars[j].is_whitespace() {
                    j += 1;
                }
                let close = if c == '{' { '}' } else { ']' };
                if chars.get(j) == Some(&close) {
                    out.push(c);
                    out.push(close);
                    i = j;
                } else {
                    out.push(c);
                    indent += 1;
                    newline(&mut out, indent);
                }
            }
            '}' | ']' => {
                indent = indent.saturating_sub(1);
                newline(&mut out, indent);
                out.push(c);
            }
            ',' => {
                out.push(c);
                newline(&mut out, indent);
            }
            ':' => out.push_str(": "),
            _ => {
                if !c.is_whitespace() {
                    out.push(c);
                }
            }
        }
        i += 1;
    }
    Some(out)
}

/// Pretty-printed XML (layout described in [`crate::xml`], 4 spaces), `None` = not XML.
/// Own small parser (no XML library): elements, attributes, text, CDATA, comments, processing instructions, a
/// DOCTYPE without internal subset; predefined and numeric entities only.
pub fn pretty_xml(value: &str) -> Option<String> {
    let trimmed = trim_ws_nl(value);
    if !(trimmed.starts_with('<') && trimmed.ends_with('>')) {
        return None;
    }
    xml::pretty(trimmed)
}

/// Default byte limit of the hex dump.
pub const DEFAULT_HEX_LIMIT: usize = 1 << 20;

/// Classic hex dump of the UTF-8 bytes: offset, 16 bytes, printable ASCII.
pub fn hex_dump(value: &str, limit: usize) -> String {
    let all = value.as_bytes();
    let bytes = &all[..all.len().min(limit)];
    let mut lines: Vec<String> = Vec::new();
    for (n, chunk) in bytes.chunks(16).enumerate() {
        let mut hex: Vec<String> = chunk.iter().map(|b| format!("{b:02x}")).collect();
        while hex.len() < 16 {
            hex.push("  ".to_owned());
        }
        let ascii: String = chunk
            .iter()
            .map(|&b| if (32..127).contains(&b) { char::from(b) } else { '.' })
            .collect();
        let mut line = String::new();
        let _ = write!(
            line,
            "{:08x}  {}  {}  |{ascii}|",
            n * 16,
            hex[..8].join(" "),
            hex[8..].join(" ")
        );
        lines.push(line);
    }
    if all.len() > limit {
        lines.push(format!("… {} more bytes", all.len() - limit));
    }
    lines.join("\n")
}
