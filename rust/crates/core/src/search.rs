//! Search texts typed into the app's filter and search fields (user, 2026-12-08): `|` separates alternatives – `ar|az`
//! finds "bar" and "baz". Inside one alternative a field keeps its own rule: the whole text as one substring
//! (`phrase`, filter fields) or every word somewhere (`words`, the menu bar search). Case is ignored. The web view
//! has the same rules in `rust/ui/src/lib/search.ts` – the panel shows hits from there, Return connects the first hit
//! found here, so both must agree.

/// A parsed search text. Empty alternatives (`foo|`, `|`) are dropped; no alternative left = no filter.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SearchQuery {
    alternatives: Vec<Vec<String>>,
}

impl SearchQuery {
    /// Each alternative is one substring (inner spaces kept, ends trimmed).
    pub fn phrase(text: &str) -> Self {
        Self::parse(text, |alt| vec![alt.to_owned()])
    }

    /// Each alternative is a list of words that must all be found.
    pub fn words(text: &str) -> Self {
        Self::parse(text, |alt| alt.split_whitespace().map(str::to_owned).collect())
    }

    fn parse(text: &str, terms: impl Fn(&str) -> Vec<String>) -> Self {
        let alternatives = text
            .to_lowercase()
            .split('|')
            .map(str::trim)
            .filter(|alt| !alt.is_empty())
            .map(terms)
            .collect();
        Self { alternatives }
    }

    /// No alternative: callers show everything (filter) or nothing (search) – their choice.
    pub fn is_empty(&self) -> bool {
        self.alternatives.is_empty()
    }

    /// True when one alternative has all its terms in the fields. Fields are compared one by one, so a term never
    /// matches across two of them. An empty query matches everything.
    pub fn matches(&self, fields: &[&str]) -> bool {
        if self.is_empty() {
            return true;
        }
        let fields: Vec<String> = fields.iter().map(|f| f.to_lowercase()).collect();
        self.alternatives.iter().any(|terms| {
            terms
                .iter()
                .all(|term| fields.iter().any(|f| f.contains(term.as_str())))
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn alternatives() {
        let q = SearchQuery::phrase("ar|az");
        let hits: Vec<&str> = ["foo", "bar", "baz"].into_iter().filter(|e| q.matches(&[e])).collect();
        assert_eq!(hits, ["bar", "baz"]);
    }

    #[test]
    fn words_and_phrases() {
        assert!(SearchQuery::words("shop prod").matches(&["prod-shop-1"]));
        assert!(!SearchQuery::phrase("shop prod").matches(&["prod-shop-1"]));
        assert!(SearchQuery::words("x | shop db").matches(&["shop", "db1.example.com"]));
        assert!(!SearchQuery::phrase("pd").matches(&["shop", "db"]));
    }

    #[test]
    fn empty() {
        assert!(SearchQuery::phrase(" | ").is_empty());
        assert!(SearchQuery::words("").matches(&["anything"]));
        assert!(!SearchQuery::phrase("a|").is_empty());
    }
}
