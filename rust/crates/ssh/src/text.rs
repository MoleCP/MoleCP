//! Small string helpers of this crate (`split` omitting empty pieces, `split` with a maximum, case-insensitive
//! contains). The general ones (`trim_blank`, `split_newlines`, control characters, base64) live in
//! `molecp_core::text`.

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
}
