//! Small string helpers of this crate (`split` omitting empty pieces, `split` with a maximum, case-insensitive
//! contains, strict base64). The general ones (`trim_blank`, `split_newlines`, control characters) live in
//! `molecp_core::text`.

use base64::Engine as _;
use base64::alphabet;
use base64::engine::{DecodePaddingMode, GeneralPurpose, GeneralPurposeConfig};

/// Split at `separator`, empty pieces omitted.
pub fn split_nonempty(s: &str, separator: char) -> impl DoubleEndedIterator<Item = &str> {
    s.split(separator).filter(|part| !part.is_empty())
}

/// Split at `separator` (omitting empty pieces) at most `max_splits` times:
/// after `max_splits` pieces the rest is returned verbatim – including separators right at its start
/// (`"a b  c"`, 2 → `["a", "b", " c"]`).
pub fn split_max(s: &str, separator: char, max_splits: usize) -> Vec<&str> {
    let mut result = Vec::new();
    if max_splits == 0 || s.is_empty() {
        if !s.is_empty() {
            result.push(s);
        }
        return result;
    }
    let mut start = 0;
    for (index, c) in s.char_indices() {
        if c != separator || index < start {
            continue;
        }
        let appended = index > start;
        if appended {
            result.push(&s[start..index]);
        }
        start = index + c.len_utf8();
        if appended && result.len() == max_splits {
            break;
        }
    }
    if start < s.len() {
        result.push(&s[start..]);
    }
    result
}

/// Case-insensitive contains (case folding by lowercasing both sides).
pub fn contains_ignoring_case(haystack: &str, needle: &str) -> bool {
    haystack.to_lowercase().contains(&needle.to_lowercase())
}

/// Strict base64 of the askpass protocol: padding required (no padding = invalid), trailing bits ignored.
const STRICT_BASE64: GeneralPurpose = GeneralPurpose::new(
    &alphabet::STANDARD,
    GeneralPurposeConfig::new()
        .with_encode_padding(true)
        .with_decode_allow_trailing_bits(true)
        .with_decode_padding_mode(DecodePaddingMode::RequireCanonical),
);

/// Decodes base64 (`None` = invalid).
pub fn decode_base64(s: &str) -> Option<Vec<u8>> {
    STRICT_BASE64.decode(s).ok()
}

/// Encodes base64 with padding.
pub fn encode_base64(bytes: &[u8]) -> String {
    STRICT_BASE64.encode(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn split_max_keeps_rest_verbatim() {
        assert_eq!(split_max("a b  c", ' ', 2), vec!["a", "b", " c"]);
        assert_eq!(
            split_max("passphrase 12 eA==", ' ', 2),
            vec!["passphrase", "12", "eA=="]
        );
        assert_eq!(split_max("  a  b", ' ', 1), vec!["a", " b"]);
        assert_eq!(split_max("OK", ' ', 1), vec!["OK"]);
        assert_eq!(split_max("OK ", ' ', 1), vec!["OK"]);
        assert_eq!(split_max("", ' ', 1), Vec::<&str>::new());
        assert_eq!(split_nonempty(":22", ':').collect::<Vec<_>>(), vec!["22"]);
    }

    #[test]
    fn base64_requires_padding() {
        assert_eq!(decode_base64("eA=="), Some(b"x".to_vec()));
        assert_eq!(decode_base64("eA"), None);
        assert_eq!(decode_base64("eB=="), Some(b"x".to_vec()));
        assert_eq!(decode_base64(""), Some(Vec::new()));
        assert_eq!(decode_base64("ssh-ed25519"), None);
        assert_eq!(encode_base64(b"x"), "eA==");
    }
}
