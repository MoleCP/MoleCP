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

const BASE64_STANDARD: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
const BASE64_URL: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";

/// The one base64 encoder (RFC 4648): 3 bytes → 4 characters, the last group padded with `=` or cut short.
fn encode_base64_with(data: &[u8], alphabet: &[u8; 64], padding: bool) -> String {
    let mut out = String::with_capacity(data.len().div_ceil(3) * 4);
    for chunk in data.chunks(3) {
        let n = (u32::from(chunk[0]) << 16)
            | (u32::from(chunk.get(1).copied().unwrap_or(0)) << 8)
            | u32::from(chunk.get(2).copied().unwrap_or(0));
        for i in 0..4 {
            if i <= chunk.len() {
                out.push(char::from(alphabet[((n >> (18 - 6 * i)) & 63) as usize]));
            } else if padding {
                out.push('=');
            }
        }
    }
    out
}

/// Standard base64 with padding (RFC 4648 §4) – askpass protocol, host key fingerprints, hashed `known_hosts` names,
/// MCP image / resource blobs, Cursor's install link.
pub fn base64(data: &[u8]) -> String {
    encode_base64_with(data, BASE64_STANDARD, true)
}

/// URL-safe base64 without padding (RFC 4648 §5) – OAuth PKCE verifier/challenge, state, short name hashes.
pub fn base64url(data: &[u8]) -> String {
    encode_base64_with(data, BASE64_URL, false)
}

/// Strict decoder of standard base64 (`None` = invalid): the askpass socket protocol and `known_hosts` read it.
/// Padding is required and must be canonical (length a multiple of 4, `=` only as the last one or two characters
/// and exactly as many as the group needs); no whitespace, no URL-safe characters. Unused low bits of the last
/// character are ignored, like OpenSSH and the former `base64` crate setup (`decode_allow_trailing_bits`) did.
pub fn decode_base64(s: &str) -> Option<Vec<u8>> {
    let bytes = s.as_bytes();
    if !bytes.len().is_multiple_of(4) {
        return None;
    }
    let mut out = Vec::with_capacity(bytes.len() / 4 * 3);
    let groups = bytes.len() / 4;
    for (index, group) in bytes.chunks(4).enumerate() {
        let pad = group.iter().rev().take_while(|&&b| b == b'=').count();
        if pad > 2 || (pad > 0 && index + 1 != groups) {
            return None;
        }
        let mut n = 0u32;
        for &b in &group[..4 - pad] {
            let value = match b {
                b'A'..=b'Z' => b - b'A',
                b'a'..=b'z' => b - b'a' + 26,
                b'0'..=b'9' => b - b'0' + 52,
                b'+' => 62,
                b'/' => 63,
                _ => return None,
            };
            n = (n << 6) | u32::from(value);
        }
        n <<= 6 * pad;
        let [_, b0, b1, b2] = n.to_be_bytes();
        out.extend_from_slice(&[b0, b1, b2][..3 - pad]);
    }
    Some(out)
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
        assert_eq!(base64url(&[0xff, 0xfe]), "__4");
        assert_eq!(base64url(b"ab"), "YWI");
    }

    #[test]
    fn base64_round_trip() {
        for len in 0..=40usize {
            let data: Vec<u8> = (0..len).map(|i| u8::try_from(i * 37 % 256).unwrap_or(0)).collect();
            assert_eq!(decode_base64(&base64(&data)), Some(data));
        }
    }

    #[test]
    fn base64_decode_is_strict() {
        assert_eq!(decode_base64(""), Some(Vec::new()));
        assert_eq!(decode_base64("TWFu"), Some(b"Man".to_vec()));
        assert_eq!(decode_base64("TQ=="), Some(b"M".to_vec()));
        assert_eq!(decode_base64("TR=="), Some(b"M".to_vec())); // unused low bits ignored
        assert_eq!(decode_base64("eB=="), Some(b"x".to_vec()));
        for bad in [
            "TQ",
            "TWE",
            "TQ=",
            "T===",
            "====",
            "TQ==TQ==",
            "TW=u",
            "TW E",
            "TQ==\n",
            "__4=",
            "TWFu\n",
            "ssh-ed25519",
        ] {
            assert_eq!(decode_base64(bad), None, "{bad:?}");
        }
    }
}
