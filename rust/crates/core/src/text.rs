//! String helpers with exactly defined character classes (blanks, newlines, control characters) and path
//! handling – the rendered configs and YAML depend on them byte for byte (`tests/golden/`).

/// Blank: Unicode category Zs plus tab (no line breaks).
pub fn is_blank(c: char) -> bool {
    matches!(
        c,
        ' ' | '\t' | '\u{00A0}' | '\u{1680}' | '\u{2000}'..='\u{200A}' | '\u{202F}' | '\u{205F}' | '\u{3000}'
    )
}

/// Trims blanks (see [`is_blank`]) on both sides.
pub fn trim_blank(s: &str) -> &str {
    s.trim_matches(is_blank)
}

/// Line separators (LF, VT, FF, CR, NEL, U+2028, U+2029) – each one splits on its own, so `\r\n` yields an extra
/// empty line.
pub fn is_newline(c: char) -> bool {
    matches!(
        c,
        '\n' | '\u{000B}' | '\u{000C}' | '\r' | '\u{0085}' | '\u{2028}' | '\u{2029}'
    )
}

/// Splits at every newline character (see [`is_newline`]).
pub fn split_newlines(s: &str) -> Vec<&str> {
    s.split(is_newline).collect()
}

/// Control character: Unicode categories Cc and Cf (line breaks, tabs, zero-width and bidi
/// format characters). Used to reject connections.yaml values that could start an own ssh config line.
pub fn is_control(c: char) -> bool {
    c.is_control()
        || matches!(
            c,
            '\u{00AD}'
                | '\u{0600}'..='\u{0605}'
                | '\u{061C}'
                | '\u{06DD}'
                | '\u{070F}'
                | '\u{0890}'..='\u{0891}'
                | '\u{08E2}'
                | '\u{180E}'
                | '\u{200B}'..='\u{200F}'
                | '\u{202A}'..='\u{202E}'
                | '\u{2060}'..='\u{2064}'
                | '\u{2066}'..='\u{206F}'
                | '\u{FEFF}'
                | '\u{FFF9}'..='\u{FFFB}'
                | '\u{110BD}'
                | '\u{110CD}'
                | '\u{13430}'..='\u{1343F}'
                | '\u{1BCA0}'..='\u{1BCA3}'
                | '\u{1D173}'..='\u{1D17A}'
                | '\u{E0001}'
                | '\u{E0020}'..='\u{E007F}'
        )
}

/// Whether the text contains any control character (connections.yaml values must not – see `unsafe_value_problem`).
pub fn has_control_characters(s: &str) -> bool {
    s.chars().any(is_control)
}

/// Last component of a path: trailing slashes are ignored, "/" stays "/", "" stays "".
pub fn last_path_component(path: &str) -> String {
    if path.is_empty() {
        return String::new();
    }
    let trimmed = path.trim_end_matches('/');
    if trimmed.is_empty() {
        return "/".to_owned();
    }
    trimmed.rsplit('/').next().unwrap_or(trimmed).to_owned()
}

/// Lower case for the ASCII keywords compared in connections.yaml (yes/no, auth, mcp).
pub fn lower(s: &str) -> String {
    s.to_lowercase()
}

/// Standard base64 with padding (RFC 4648 §4) – MCP image / resource blobs, Cursor's install link.
pub fn base64(data: &[u8]) -> String {
    const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(data.len().div_ceil(3) * 4);
    for chunk in data.chunks(3) {
        let b = [
            chunk[0],
            chunk.get(1).copied().unwrap_or(0),
            chunk.get(2).copied().unwrap_or(0),
        ];
        let n = (u32::from(b[0]) << 16) | (u32::from(b[1]) << 8) | u32::from(b[2]);
        for i in 0..4 {
            if i <= chunk.len() {
                out.push(char::from(ALPHABET[((n >> (18 - 6 * i)) & 63) as usize]));
            } else {
                out.push('=');
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn last_component() {
        assert_eq!(last_path_component("/var/run/mysqld/mysqld.sock"), "mysqld.sock");
        assert_eq!(last_path_component("/mnt/reports/"), "reports");
        assert_eq!(last_path_component("/"), "/");
        assert_eq!(last_path_component("127.0.0.1:5432"), "127.0.0.1:5432");
    }

    #[test]
    fn control_and_blank() {
        assert!(has_control_characters("a\nb"));
        assert!(has_control_characters("a\u{202E}b"));
        assert!(!has_control_characters("a b"));
        assert_eq!(trim_blank("\t x \u{00A0}"), "x");
        assert_eq!(split_newlines("a\r\nb"), vec!["a", "", "b"]);
    }

    #[test]
    fn base64_padding() {
        assert_eq!(base64(b""), "");
        assert_eq!(base64(b"Man"), "TWFu");
        assert_eq!(base64(b"Ma"), "TWE=");
        assert_eq!(base64(b"M"), "TQ==");
        assert_eq!(base64(&[0xff, 0xfe]), "//4=");
    }
}
