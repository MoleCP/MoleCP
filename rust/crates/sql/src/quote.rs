//! Identifier and literal quoting per engine (`SQLQuote`). Every identifier or value the Data tab puts into
//! a statement goes through here – never concatenate them without quoting (rule in `30-ssh-security-keys.md`).

use molecp_core::models::DatabaseEngine;
use molecp_core::text::has_control_characters;

use crate::text::is_plain_number;

/// `` `name` `` (MySQL) / `"name"` (PostgreSQL), the quote character doubled inside.
pub fn identifier(name: &str, engine: DatabaseEngine) -> String {
    let quote = if engine == DatabaseEngine::Mysql { '`' } else { '"' };
    let doubled: String = [quote, quote].iter().collect();
    format!("{quote}{}{quote}", name.replace(quote, &doubled))
}

/// `'…'` with `'` doubled. `None` for text the read-only check would refuse or that could be read differently by the
/// server (backslash – escaping depends on server settings – and control characters).
pub fn literal(value: &str) -> Option<String> {
    if value.contains('\\') || has_control_characters(value) {
        return None;
    }
    Some(format!("'{}'", value.replace('\'', "''")))
}

/// A value for a quick filter: numbers as they are, everything else as a string literal.
pub fn value(value: &str) -> Option<String> {
    if is_plain_number(value) {
        return Some(value.to_owned());
    }
    literal(value)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quoting() {
        assert_eq!(identifier("order`s", DatabaseEngine::Mysql), "`order``s`");
        assert_eq!(identifier("my\"table", DatabaseEngine::Postgresql), "\"my\"\"table\"");
        assert_eq!(literal("O'Brien").as_deref(), Some("'O''Brien'"));
        assert_eq!(literal("a\\b"), None);
        assert_eq!(literal("a\u{202E}b"), None);
        assert_eq!(value("-1.5").as_deref(), Some("-1.5"));
        assert_eq!(value("12abc").as_deref(), Some("'12abc'"));
    }
}
