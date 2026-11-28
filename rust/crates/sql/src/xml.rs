//! Minimal XML parser + pretty printer for the value viewer (layout checked against macOS's `XMLDocument`
//! pretty printing on macOS 26): XML declaration first
//! (`standalone="yes"` when the value had a declaration), 4 spaces per level, whitespace-only text dropped, empty
//! elements as `<b></b>`, text inline, an element after text stays on the text's line. Display only – a value this
//! parser does not understand is simply shown unformatted.

use std::fmt::Write as _;

#[derive(Debug, Clone)]
enum Node {
    Element {
        name: String,
        attributes: Vec<(String, String)>,
        children: Vec<Node>,
    },
    Text(String),
    CData(String),
    Comment(String),
    Pi(String),
}

impl Node {
    fn is_text(&self) -> bool {
        matches!(self, Self::Text(_) | Self::CData(_))
    }
}

/// Not well-formed XML.
#[derive(Debug)]
struct Malformed;

struct Parser<'a> {
    s: &'a str,
    pos: usize,
}

impl Parser<'_> {
    fn rest(&self) -> &str {
        &self.s[self.pos..]
    }

    fn eat(&mut self, prefix: &str) -> bool {
        if self.rest().starts_with(prefix) {
            self.pos += prefix.len();
            true
        } else {
            false
        }
    }

    fn skip_space(&mut self) {
        let rest = self.rest();
        let trimmed = rest.trim_start_matches([' ', '\t', '\r', '\n']);
        self.pos += rest.len() - trimmed.len();
    }

    /// Text up to `end` (consumed), `None` if missing.
    fn until(&mut self, end: &str) -> Option<String> {
        let found = self.rest().find(end)?;
        let text = self.rest()[..found].to_owned();
        self.pos += found + end.len();
        Some(text)
    }

    fn name(&mut self) -> Option<String> {
        let rest = self.rest();
        let len = rest
            .char_indices()
            .find(|(_, c)| c.is_whitespace() || matches!(c, '/' | '>' | '=' | '<' | '"' | '\'' | '?'))
            .map_or(rest.len(), |(i, _)| i);
        let name = rest[..len].to_owned();
        let first = name.chars().next()?;
        if !(first.is_alphabetic() || first == '_' || first == ':') {
            return None;
        }
        self.pos += len;
        Some(name)
    }

    /// A comment or processing instruction between top-level nodes; `Err` = malformed.
    fn misc(&mut self) -> Result<Option<Node>, Malformed> {
        self.skip_space();
        if self.eat("<!--") {
            return self.until("-->").map(|t| Some(Node::Comment(t))).ok_or(Malformed);
        }
        if self.rest().starts_with("<?") {
            self.pos += 2;
            return self.until("?>").map(|t| Some(Node::Pi(t))).ok_or(Malformed);
        }
        Ok(None)
    }

    fn element(&mut self) -> Option<Node> {
        if !self.eat("<") {
            return None;
        }
        let name = self.name()?;
        let mut attributes: Vec<(String, String)> = Vec::new();
        loop {
            let before = self.pos;
            self.skip_space();
            if self.eat("/>") {
                return Some(Node::Element {
                    name,
                    attributes,
                    children: Vec::new(),
                });
            }
            if self.eat(">") {
                break;
            }
            if self.pos == before {
                return None; // attributes need whitespace in front
            }
            let key = self.name()?;
            self.skip_space();
            if !self.eat("=") {
                return None;
            }
            self.skip_space();
            let quote = self.rest().chars().next().filter(|c| *c == '"' || *c == '\'')?;
            self.pos += 1;
            let raw = self.until(&quote.to_string())?;
            if raw.contains('<') || attributes.iter().any(|(k, _)| *k == key) {
                return None;
            }
            attributes.push((key, decode(&raw)?));
        }
        let mut children: Vec<Node> = Vec::new();
        loop {
            if self.rest().is_empty() {
                return None;
            }
            if self.eat("</") {
                let end = self.name()?;
                self.skip_space();
                if end != name || !self.eat(">") {
                    return None;
                }
                return Some(Node::Element {
                    name,
                    attributes,
                    children,
                });
            }
            if self.eat("<!--") {
                children.push(Node::Comment(self.until("-->")?));
            } else if self.eat("<![CDATA[") {
                children.push(Node::CData(self.until("]]>")?));
            } else if self.eat("<?") {
                children.push(Node::Pi(self.until("?>")?));
            } else if self.rest().starts_with('<') {
                children.push(self.element()?);
            } else {
                let end = self.rest().find('<').unwrap_or(self.rest().len());
                let raw = self.rest()[..end].to_owned();
                self.pos += end;
                children.push(Node::Text(decode(&raw)?));
            }
        }
    }
}

/// Predefined and numeric entities; anything else (undeclared entity, bare `&`) is no well-formed XML.
fn decode(raw: &str) -> Option<String> {
    let mut out = String::with_capacity(raw.len());
    let mut rest = raw;
    while let Some(amp) = rest.find('&') {
        out.push_str(&rest[..amp]);
        let after = &rest[amp + 1..];
        let semi = after.find(';')?;
        let entity = &after[..semi];
        let c = match entity {
            "amp" => '&',
            "lt" => '<',
            "gt" => '>',
            "quot" => '"',
            "apos" => '\'',
            _ => {
                let code = if let Some(hex) = entity.strip_prefix("#x") {
                    u32::from_str_radix(hex, 16).ok()?
                } else {
                    entity.strip_prefix('#')?.parse().ok()?
                };
                char::from_u32(code)?
            }
        };
        out.push(c);
        rest = &after[semi + 1..];
    }
    out.push_str(rest);
    Some(out)
}

fn escape_text(text: &str) -> String {
    text.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;")
}

fn escape_attribute(text: &str) -> String {
    escape_text(text).replace('"', "&quot;")
}

fn write_node(node: &Node, depth: usize, out: &mut String) {
    match node {
        Node::Text(text) => out.push_str(&escape_text(text)),
        Node::CData(text) => {
            out.push_str("<![CDATA[");
            out.push_str(text);
            out.push_str("]]>");
        }
        Node::Comment(text) => {
            out.push_str("<!--");
            out.push_str(text);
            out.push_str("-->");
        }
        Node::Pi(text) => {
            out.push_str("<?");
            out.push_str(text);
            out.push_str("?>");
        }
        Node::Element {
            name,
            attributes,
            children,
        } => {
            out.push('<');
            out.push_str(name);
            for (key, value) in attributes {
                let _ = write!(out, " {key}=\"{}\"", escape_attribute(value));
            }
            out.push('>');
            let children: Vec<&Node> = children
                .iter()
                .filter(|c| !matches!(c, Node::Text(t) if t.trim().is_empty()))
                .collect();
            let mut previous: Option<&Node> = None;
            for child in &children {
                let new_line = if child.is_text() {
                    previous.is_some_and(|p| !p.is_text())
                } else {
                    previous.is_none_or(|p| !p.is_text())
                };
                if new_line {
                    out.push('\n');
                    out.push_str(&"    ".repeat(depth + 1));
                }
                write_node(child, depth + 1, out);
                previous = Some(child);
            }
            if children.last().is_some_and(|c| !c.is_text()) {
                out.push('\n');
                out.push_str(&"    ".repeat(depth));
            }
            out.push_str("</");
            out.push_str(name);
            out.push('>');
        }
    }
}

/// `text` starts with `<` and ends with `>` (checked by the caller).
pub fn pretty(text: &str) -> Option<String> {
    let mut p = Parser { s: text, pos: 0 };
    let mut standalone: Option<String> = None;
    if p.rest().starts_with("<?xml") && p.rest()[5..].starts_with([' ', '\t', '\r', '\n', '?']) {
        p.pos += 5;
        let declaration = p.until("?>")?;
        let value = declaration
            .split_once("standalone")
            .and_then(|(_, rest)| rest.split(['"', '\'']).nth(1))
            .unwrap_or("yes");
        standalone = Some(value.to_owned());
    }
    let mut before: Vec<Node> = Vec::new();
    let mut doctype: Option<String> = None;
    loop {
        if let Some(node) = p.misc().ok()? {
            before.push(node);
            continue;
        }
        if doctype.is_none() && p.eat("<!DOCTYPE") {
            let body = p.until(">")?;
            if body.contains('[') {
                return None; // internal subset: not supported
            }
            doctype = Some(format!("<!DOCTYPE{body}>"));
            continue;
        }
        break;
    }
    let root = p.element()?;
    let mut after: Vec<Node> = Vec::new();
    while let Some(node) = p.misc().ok()? {
        after.push(node);
    }
    p.skip_space();
    if !p.rest().is_empty() {
        return None; // a second root or text after the root
    }
    let mut out = String::from("<?xml version=\"1.0\" encoding=\"UTF-8\"");
    if let Some(value) = standalone {
        let _ = write!(out, " standalone=\"{value}\"");
    }
    out.push_str("?>\n");
    if let Some(doctype) = doctype {
        out.push_str(&doctype);
        out.push_str("\n\n");
    }
    for node in &before {
        write_node(node, 0, &mut out);
        out.push('\n');
    }
    write_node(&root, 0, &mut out);
    for node in &after {
        out.push('\n');
        write_node(node, 0, &mut out);
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn layout_like_xml_document() {
        let cases = [
            (
                "<a><b x=\"1\">t</b></a>",
                Some("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<a>\n    <b x=\"1\">t</b>\n</a>"),
            ),
            ("<a>", None),
            (
                "<?xml version=\"1.0\"?><a><b/><c>x<d/>y</c></a>",
                Some(
                    "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n<a>\n    <b></b>\n    <c>x<d></d>\n        y</c>\n</a>",
                ),
            ),
            (
                "<a>\n  <b>t</b>\n  <!-- c -->\n</a>",
                Some("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<a>\n    <b>t</b>\n    <!-- c -->\n</a>"),
            ),
            (
                "<a><![CDATA[x<y]]><b/></a>",
                Some("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<a><![CDATA[x<y]]><b></b>\n</a>"),
            ),
            (
                "<a x='1' y=\"&amp;\">&lt;t&gt; &quot;q&quot;</a>",
                Some("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<a x=\"1\" y=\"&amp;\">&lt;t&gt; \"q\"</a>"),
            ),
            (
                "<r><e></e><f>  </f></r>",
                Some("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<r>\n    <e></e>\n    <f></f>\n</r>"),
            ),
            (
                "<a>t<b>u</b></a>",
                Some("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<a>t<b>u</b>\n</a>"),
            ),
            ("<a/><b/>", None),
            (
                "<!DOCTYPE a><a/>",
                Some("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<!DOCTYPE a>\n\n<a></a>"),
            ),
            (
                "<a>&#65;&#x42;</a>",
                Some("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<a>AB</a>"),
            ),
            (
                "<a b='x\"y'>'</a>",
                Some("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<a b=\"x&quot;y\">'</a>"),
            ),
            (
                "<a><?pi data?><b>ü</b></a>",
                Some("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<a>\n    <?pi data?>\n    <b>ü</b>\n</a>"),
            ),
        ];
        for (input, expected) in cases {
            assert_eq!(pretty(input).as_deref(), expected, "{input}");
        }
    }
}
