//! String helpers of the SQL crate (whitespace/newline trimming, UTF-16 ranges, number parsing incl. hex floats,
//! natural sort order) plus a few anchored regular expressions written out by hand (no regex dependency – each
//! one is spelled out next to its pattern).

use std::cmp::Ordering;

use molecp_core::text::{is_blank, is_newline};

/// Blank or newline character.
pub fn is_ws_nl(c: char) -> bool {
    is_blank(c) || is_newline(c)
}

/// Trims blanks and newlines on both sides.
pub fn trim_ws_nl(s: &str) -> &str {
    s.trim_matches(is_ws_nl)
}

/// UTF-16 code units of `s` (editor offsets).
pub fn utf16(s: &str) -> Vec<u16> {
    s.encode_utf16().collect()
}

/// Text of a UTF-16 range – out-of-range parts are clamped (never panics), split surrogates become U+FFFD.
pub fn substring(u: &[u16], location: usize, length: usize) -> String {
    let start = location.min(u.len());
    let end = location.saturating_add(length).min(u.len());
    String::from_utf16_lossy(&u[start..end])
}

/// `^-?[0-9]+(\.[0-9]+)?$` (`$` = end of input).
pub fn is_plain_number(s: &str) -> bool {
    let s = s.strip_prefix('-').unwrap_or(s);
    let (int, frac) = match s.split_once('.') {
        Some((i, f)) => (i, Some(f)),
        None => (s, None),
    };
    let digits = |p: &str| !p.is_empty() && p.bytes().all(|b| b.is_ascii_digit());
    digits(int) && frac.is_none_or(digits)
}

/// `^-?[0-9]+(\.[0-9]+)?([eE][-+]?[0-9]+)?$` (export: numbers stay unquoted in JSON/SQL).
pub fn is_number_with_exponent(s: &str) -> bool {
    match s.find(['e', 'E']) {
        Some(pos) => is_plain_number(&s[..pos]) && is_exponent(&s[pos + 1..]),
        None => is_plain_number(s),
    }
}

/// `[-+]?[0-9]+` (whole string).
fn is_exponent(s: &str) -> bool {
    let s = s.strip_prefix(['-', '+']).unwrap_or(s);
    !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit())
}

/// Number parsing: decimal (also `.5`, `5.`, exponent), `inf`/`infinity`/`nan`, and hexadecimal floats
/// (`0x10`, `0x1p3`) – Rust's `f64::from_str` lacks the hex form. No surrounding whitespace.
pub fn parse_double(s: &str) -> Option<f64> {
    let (negative, body) = match s.as_bytes().first() {
        Some(b'-') => (true, &s[1..]),
        Some(b'+') => (false, &s[1..]),
        _ => (false, s),
    };
    if let Some(hex) = body.strip_prefix("0x").or_else(|| body.strip_prefix("0X")) {
        let value = parse_hex_float(hex)?;
        return Some(if negative { -value } else { value });
    }
    if body.contains('_') {
        return None;
    }
    s.parse::<f64>().ok()
}

/// `[0-9a-fA-F]+(\.[0-9a-fA-F]*)?([pP][-+]?[0-9]+)?` after `0x`.
fn parse_hex_float(s: &str) -> Option<f64> {
    let (mantissa, exponent) = match s.find(['p', 'P']) {
        Some(pos) => (&s[..pos], Some(&s[pos + 1..])),
        None => (s, None),
    };
    let (int, frac) = match mantissa.split_once('.') {
        Some((i, f)) => (i, f),
        None => (mantissa, ""),
    };
    if int.is_empty() {
        return None;
    }
    let mut value = 0.0_f64;
    for c in int.chars() {
        value = value * 16.0 + f64::from(c.to_digit(16)?);
    }
    let mut scale = 1.0 / 16.0;
    for c in frac.chars() {
        value += f64::from(c.to_digit(16)?) * scale;
        scale /= 16.0;
    }
    if let Some(exponent) = exponent {
        if !is_exponent(exponent) {
            return None;
        }
        let e: i32 = exponent.parse().ok()?;
        value *= 2f64.powi(e);
    }
    Some(value)
}

/// Approximation of `localizedStandardCompare` (Finder order) for the local sort of query results: digit runs compare
/// numerically, letters case- and accent-insensitively first; ties are broken by accents, then lower case before upper
/// case, then fewer leading zeros. ICU's full collation (punctuation weights, all scripts) is not reproduced.
pub fn localized_standard_compare(a: &str, b: &str) -> Ordering {
    let ka = collation_key(a);
    let kb = collation_key(b);
    let primary = |k: &[Unit]| -> Vec<Primary> { k.iter().map(|u| u.primary.clone()).collect() };
    primary(&ka)
        .cmp(&primary(&kb))
        .then_with(|| ka.iter().map(|u| u.accent).cmp(kb.iter().map(|u| u.accent)))
        .then_with(|| ka.iter().map(|u| u.case).cmp(kb.iter().map(|u| u.case)))
        .then_with(|| ka.iter().map(|u| u.zeros).cmp(kb.iter().map(|u| u.zeros)))
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
enum Primary {
    /// Punctuation and spaces sort before digits and letters (ICU default).
    Other(char),
    /// Digit run without leading zeros: compared by length, then digits.
    Number(usize, String),
    Letter(char),
}

#[derive(Debug, Clone)]
struct Unit {
    primary: Primary,
    accent: u8,
    case: u8,
    zeros: usize,
}

fn collation_key(s: &str) -> Vec<Unit> {
    let mut units = Vec::new();
    let chars: Vec<char> = s.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        if c.is_ascii_digit() {
            let start = i;
            while i < chars.len() && chars[i].is_ascii_digit() {
                i += 1;
            }
            let run: String = chars[start..i].iter().collect();
            let trimmed = run.trim_start_matches('0');
            let digits = if trimmed.is_empty() { "0" } else { trimmed };
            units.push(Unit {
                primary: Primary::Number(digits.len(), digits.to_owned()),
                accent: 0,
                case: 0,
                zeros: run.len() - digits.len(),
            });
            continue;
        }
        let (base, accent) = fold_accent(c);
        let lower = base.to_lowercase().next().unwrap_or(base);
        let primary = if base.is_alphanumeric() {
            Primary::Letter(lower)
        } else {
            Primary::Other(base)
        };
        units.push(Unit {
            primary,
            accent,
            case: u8::from(c.is_uppercase()),
            zeros: 0,
        });
        i += 1;
    }
    units
}

/// Base letter of the common Latin accented letters (German umlauts and French/Spanish accents in the data).
fn fold_accent(c: char) -> (char, u8) {
    let base = match c {
        'à'..='å' => 'a',
        'À'..='Å' => 'A',
        'ç' => 'c',
        'Ç' => 'C',
        'è'..='ë' => 'e',
        'È'..='Ë' => 'E',
        'ì'..='ï' => 'i',
        'Ì'..='Ï' => 'I',
        'ñ' => 'n',
        'Ñ' => 'N',
        'ò'..='ö' | 'ø' => 'o',
        'Ò'..='Ö' | 'Ø' => 'O',
        'ù'..='ü' => 'u',
        'Ù'..='Ü' => 'U',
        'ý' | 'ÿ' => 'y',
        'Ý' => 'Y',
        'ß' => 's',
        _ => return (c, 0),
    };
    (base, 1)
}

/// Stable merge sort with a "less than" predicate. Unlike `slice::sort_by` it never panics when the predicate is no
/// total order (NaN values, mixed numbers and text in a column).
pub fn stable_sort<T: Clone>(items: &mut Vec<T>, less: &impl Fn(&T, &T) -> bool) {
    if items.len() < 2 {
        return;
    }
    let right = items.split_off(items.len() / 2);
    let mut left = std::mem::take(items);
    let mut right = right;
    stable_sort(&mut left, less);
    stable_sort(&mut right, less);
    let mut merged = Vec::with_capacity(left.len() + right.len());
    let mut l = left.into_iter().peekable();
    let mut r = right.into_iter().peekable();
    loop {
        match (l.peek(), r.peek()) {
            (Some(a), Some(b)) => {
                // take from the right only when it is strictly smaller – keeps equal elements in order
                if less(b, a) {
                    merged.extend(r.next());
                } else {
                    merged.extend(l.next());
                }
            }
            (Some(_), None) => merged.extend(l.next()),
            (None, Some(_)) => merged.extend(r.next()),
            (None, None) => break,
        }
    }
    *items = merged;
}

/// ICU `\w` for `\b` in the read-only check's patterns: letters, numbers, `_`, joiners and the common combining marks.
/// Slightly narrower than ICU (rare marks count as non-word here) – that only adds word boundaries, so a forbidden
/// phrase is found at least wherever ICU would find it (errs towards rejecting).
pub fn is_regex_word(c: char) -> bool {
    c.is_alphanumeric()
        || c == '_'
        || matches!(c, '\u{200C}' | '\u{200D}' | '\u{0300}'..='\u{036F}' | '\u{1AB0}'..='\u{1AFF}' | '\u{1DC0}'..='\u{1DFF}')
        || matches!(c, '\u{20D0}'..='\u{20FF}' | '\u{FE20}'..='\u{FE2F}')
}

/// Whether `text` contains `words` as a phrase: `\bw1\s+w2\s+…\b` (ICU `\s` = Unicode `White_Space`).
pub fn contains_phrase(text: &str, words: &[&str]) -> bool {
    let chars: Vec<char> = text.chars().collect();
    (0..chars.len()).any(|start| phrase_at(&chars, start, words))
}

fn phrase_at(chars: &[char], start: usize, words: &[&str]) -> bool {
    if start > 0 && is_regex_word(chars[start - 1]) {
        return false;
    }
    let mut i = start;
    for (n, word) in words.iter().enumerate() {
        if n > 0 {
            let spaces = i;
            while i < chars.len() && chars[i].is_whitespace() {
                i += 1;
            }
            if i == spaces {
                return false;
            }
        }
        for w in word.chars() {
            if chars.get(i) != Some(&w) {
                return false;
            }
            i += 1;
        }
    }
    chars.get(i).is_none_or(|&c| !is_regex_word(c))
}

/// `Character.isHexDigit`: 0-9, a-f, A-F and their fullwidth forms.
pub fn is_hex_digit(c: char) -> bool {
    c.is_ascii_hexdigit() || matches!(c, '\u{FF10}'..='\u{FF19}' | '\u{FF21}'..='\u{FF26}' | '\u{FF41}'..='\u{FF46}')
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers() {
        assert!(
            is_plain_number("42") && is_plain_number("-1.5") && !is_plain_number("12abc") && !is_plain_number("1.")
        );
        assert!(!is_plain_number("42\n") && !is_plain_number("") && !is_plain_number("-"));
        assert!(is_number_with_exponent("1e5") && is_number_with_exponent("-2.5E-3") && !is_number_with_exponent("1e"));
        assert_eq!(parse_double("0x10"), Some(16.0));
        assert_eq!(parse_double("0x1p3"), Some(8.0));
        assert_eq!(parse_double(".5"), Some(0.5));
        assert_eq!(parse_double("5."), Some(5.0));
        assert_eq!(parse_double(" 1"), None);
        assert_eq!(parse_double("1_0"), None);
        assert!(parse_double("nan").is_some_and(f64::is_nan));
    }

    #[test]
    fn phrases() {
        assert!(contains_phrase("select * from t for  update", &["for", "update"]));
        assert!(!contains_phrase("select * from t forupdate", &["for", "update"]));
        assert!(!contains_phrase("x into_y", &["into"]));
        assert!(contains_phrase("a$into", &["into"]));
        assert!(contains_phrase("for\u{0B}update", &["for", "update"]));
        assert!(!contains_phrase("x into² y", &["into"]));
    }

    #[test]
    fn standard_compare() {
        use Ordering::{Greater, Less};
        let cases = [
            ("a", "A", Less),
            ("a", "b", Less),
            ("A", "b", Less),
            ("x2", "x10", Less),
            ("x02", "x2", Greater),
            ("ä", "b", Less),
            ("a b", "ab", Less),
            ("", "a", Less),
            ("Ab", "aB", Greater),
            ("1.5", "1.10", Less),
            ("é", "e", Greater),
            ("a1b", "a01b", Less),
        ];
        for (a, b, expected) in cases {
            assert_eq!(localized_standard_compare(a, b), expected, "{a} vs {b}");
        }
    }

    #[test]
    fn sort_is_stable_and_total_order_free() {
        let mut v = vec![(1, 'a'), (0, 'b'), (1, 'c'), (0, 'd')];
        stable_sort(&mut v, &|x: &(i32, char), y: &(i32, char)| x.0 < y.0);
        assert_eq!(v, vec![(0, 'b'), (0, 'd'), (1, 'a'), (1, 'c')]);
        let mut f = vec![f64::NAN, 1.0, f64::NAN, 0.0];
        stable_sort(&mut f, &|a: &f64, b: &f64| a < b);
        assert_eq!(f.len(), 4);
    }
}
