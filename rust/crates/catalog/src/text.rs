//! String helpers of this crate (whitespace/newline trimming, splitting without empty parts, character counts on
//! approximated grapheme clusters, case-insensitive comparison).
//! The generic ones (`.whitespaces`, `.newlines`) live in `molecp_core::text`.

use molecp_core::text::{is_blank, is_newline};

/// Blank or newline character.
pub fn is_blank_or_newline(c: char) -> bool {
    is_blank(c) || is_newline(c)
}

/// Trims blanks and newlines on both sides.
pub fn trim_ws_nl(s: &str) -> &str {
    s.trim_matches(is_blank_or_newline)
}

/// ICU regex `\s` (`[\t\n\f\r\p{Z}]`) – for stripping trailing whitespace like `\s+$`.
pub fn is_icu_space(c: char) -> bool {
    (is_blank(c) && c != '\t') || matches!(c, '\t' | '\n' | '\u{000C}' | '\r' | '\u{2028}' | '\u{2029}')
}

/// Split at `separator`, empty parts omitted: `"a..b"` → `["a", "b"]`.
pub fn split_omitting_empty(s: &str, separator: char) -> Vec<&str> {
    s.split(separator).filter(|p| !p.is_empty()).collect()
}

/// Split at "\n" on grapheme clusters: "\r\n" is one character and therefore no separator.
/// `omit_empty` drops empty parts.
pub fn split_lf_lines(s: &str, omit_empty: bool) -> Vec<&str> {
    let mut parts = Vec::new();
    let mut start = 0;
    let mut previous = '\0';
    for (index, c) in s.char_indices() {
        if c == '\n' && previous != '\r' {
            parts.push(&s[start..index]);
            start = index + 1;
        }
        previous = c;
    }
    parts.push(&s[start..]);
    if omit_empty {
        parts.retain(|p| !p.is_empty());
    }
    parts
}

/// Characters that extend the previous character (combining marks, variation selectors, joiners).
/// An approximation of the grapheme rules, enough for search words and table names.
fn is_extend(c: char) -> bool {
    matches!(
        c,
        '\u{0300}'..='\u{036F}'
            | '\u{0483}'..='\u{0489}'
            | '\u{0591}'..='\u{05BD}'
            | '\u{0610}'..='\u{061A}'
            | '\u{064B}'..='\u{065F}'
            | '\u{1AB0}'..='\u{1AFF}'
            | '\u{1DC0}'..='\u{1DFF}'
            | '\u{200C}'..='\u{200D}'
            | '\u{20D0}'..='\u{20FF}'
            | '\u{FE00}'..='\u{FE0F}'
            | '\u{FE20}'..='\u{FE2F}'
            | '\u{1F3FB}'..='\u{1F3FF}'
            | '\u{E0020}'..='\u{E007F}'
            | '\u{E0100}'..='\u{E01EF}'
    )
}

/// The text split into characters (approximated grapheme clusters, "\r\n" is one).
pub fn characters(s: &str) -> Vec<&str> {
    let mut clusters = Vec::new();
    let mut start = 0;
    let mut previous: Option<char> = None;
    for (index, c) in s.char_indices() {
        let joins = previous.is_some_and(|p| (p == '\r' && c == '\n') || p == '\u{200D}') || is_extend(c);
        if index > 0 && !joins {
            clusters.push(&s[start..index]);
            start = index;
        }
        previous = Some(c);
    }
    if start < s.len() {
        clusters.push(&s[start..]);
    }
    clusters
}

/// Number of characters (approximated grapheme clusters).
pub fn char_count(s: &str) -> usize {
    characters(s).len()
}

/// The first `n` characters (approximated grapheme clusters).
pub fn prefix_chars(s: &str, n: usize) -> &str {
    let end: usize = characters(s).iter().take(n).map(|c| c.len()).sum();
    &s[..end]
}

/// Case-insensitive equality (full case folding: "Straße" equals "STRASSE").
pub fn case_insensitive_eq(a: &str, b: &str) -> bool {
    a == b || fold(a) == fold(b)
}

fn fold(s: &str) -> String {
    s.to_uppercase().to_lowercase()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn helpers() {
        assert_eq!(trim_ws_nl("\n a b \r\n"), "a b");
        assert_eq!(split_omitting_empty("a..b.", '.'), vec!["a", "b"]);
        assert_eq!(split_lf_lines("a\nb\r\nc\n\nd", true), vec!["a", "b\r\nc", "d"]);
        assert_eq!(split_lf_lines("a\n", false), vec!["a", ""]);
        assert_eq!(char_count("e\u{301}x"), 2);
        assert_eq!(prefix_chars("e\u{301}xy", 2), "e\u{301}x");
        assert_eq!(prefix_chars("ab", 5), "ab");
        assert!(case_insensitive_eq("Straße", "STRASSE"));
        assert!(case_insensitive_eq("Shop.Orders", "shop.orders"));
        assert!(!case_insensitive_eq("a", "b"));
    }
}
