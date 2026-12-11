//! Drag and drop sorting (user, 2026-12-11): a list is put into the order the UI sends as the complete list of ids.
//! The UI is not trusted to send every item exactly once – anything else is refused, nothing is lost or doubled.

/// Puts `items` into the order of `ids` (each item's id exactly once). On a mismatch `items` stays unchanged.
///
/// # Errors
/// When `ids` is not exactly the set of the items' ids (missing, unknown or doubled) – the list changed meanwhile.
pub fn reorder<T>(items: &mut Vec<T>, ids: &[String], id_of: impl Fn(&T) -> &str) -> Result<(), String> {
    let changed = || "The list changed meanwhile – try again.".to_owned();
    let unique: std::collections::HashSet<&str> = ids.iter().map(String::as_str).collect();
    let present: std::collections::HashSet<&str> = items.iter().map(&id_of).collect();
    if ids.len() != items.len() || unique.len() != ids.len() || present != unique {
        return Err(changed());
    }
    let mut rest: Vec<Option<T>> = std::mem::take(items).into_iter().map(Some).collect();
    for id in ids {
        if let Some(at) = rest.iter().position(|x| x.as_ref().is_some_and(|x| id_of(x) == id)) {
            items.extend(rest[at].take());
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ids(list: &[&str]) -> Vec<String> {
        list.iter().map(|s| (*s).to_owned()).collect()
    }

    #[test]
    fn reorders_only_a_permutation() {
        let mut list = vec!["a", "b", "c"];
        assert!(reorder(&mut list, &ids(&["c", "a", "b"]), |x| x).is_ok());
        assert_eq!(list, ["c", "a", "b"]);
        // items with a doubled id are never dropped
        let mut doubled = vec!["a", "a"];
        assert!(reorder(&mut doubled, &ids(&["a", "b"]), |x| x).is_err());
        for bad in [
            &["c", "a"][..],
            &["c", "a", "a"],
            &["c", "a", "x"],
            &["c", "a", "b", "b"],
        ] {
            let before = list.clone();
            assert!(reorder(&mut list, &ids(bad), |x| x).is_err(), "{bad:?}");
            assert_eq!(list, before, "unchanged on a mismatch");
        }
    }
}
