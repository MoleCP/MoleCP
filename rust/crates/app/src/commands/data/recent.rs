//! Earlier arguments of the MCP tools run in the Data tab ("Recent", ADR 0075). They are often personal data (a login,
//! an e-mail address), so they live only in this process and are gone when the app quits – never in a file or a log.

use std::collections::{BTreeMap, HashMap, VecDeque};

use serde::Serialize;

/// Entries kept per tool.
const PER_TOOL: usize = 10;
/// Arguments larger than this (bytes) are not kept – a pasted document is no quick entry.
const MAX_BYTES: usize = 64 * 1024;

/// One run that got an answer.
#[derive(Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Recent {
    pub values: BTreeMap<String, String>,
    /// Rows of the answer, `None` when it was no table
    pub rows: Option<usize>,
    /// Unix seconds
    pub at: i64,
}

impl std::fmt::Debug for Recent {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Recent").field("at", &self.at).finish_non_exhaustive()
    }
}

#[derive(Debug, Default)]
pub struct RecentArguments {
    /// server → tool → newest first
    tools: HashMap<String, HashMap<String, VecDeque<Recent>>>,
}

impl RecentArguments {
    /// Remembers the arguments of a run; the same arguments again move to the top.
    pub fn record(
        &mut self,
        server: &str,
        tool: &str,
        values: &BTreeMap<String, String>,
        rows: Option<usize>,
        at: i64,
    ) {
        let size: usize = values.iter().map(|(k, v)| k.len() + v.len()).sum();
        if values.is_empty() || size > MAX_BYTES {
            return;
        }
        let list = self
            .tools
            .entry(server.to_owned())
            .or_default()
            .entry(tool.to_owned())
            .or_default();
        list.retain(|r| r.values != *values);
        list.push_front(Recent {
            values: values.clone(),
            rows,
            at,
        });
        list.truncate(PER_TOOL);
    }

    pub fn list(&self, server: &str, tool: &str) -> Vec<Recent> {
        self.tools
            .get(server)
            .and_then(|t| t.get(tool))
            .map(|l| l.iter().cloned().collect())
            .unwrap_or_default()
    }

    pub fn clear(&mut self, server: &str, tool: &str) {
        if let Some(tools) = self.tools.get_mut(server) {
            tools.remove(tool);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn values(login: &str) -> BTreeMap<String, String> {
        BTreeMap::from([("query".to_owned(), login.to_owned())])
    }

    #[test]
    fn newest_first_without_repeats() {
        let mut recent = RecentArguments::default();
        for i in 0..12 {
            recent.record("mcp:a/b", "search", &values(&format!("u{i}")), Some(i), 100);
        }
        recent.record("mcp:a/b", "search", &values("u5"), None, 200);
        let list = recent.list("mcp:a/b", "search");
        assert_eq!(list.len(), PER_TOOL);
        assert_eq!(
            (list[0].values.clone(), list[0].rows, list[0].at),
            (values("u5"), None, 200)
        );
        assert_eq!(list.iter().filter(|r| r.values == values("u5")).count(), 1);
        assert!(recent.list("mcp:a/b", "other").is_empty() && recent.list("mcp:x/b", "search").is_empty());
        recent.clear("mcp:a/b", "search");
        assert!(recent.list("mcp:a/b", "search").is_empty());
    }

    #[test]
    fn nothing_to_repeat_is_not_kept() {
        let mut recent = RecentArguments::default();
        recent.record("s", "t", &BTreeMap::new(), None, 1);
        recent.record("s", "t", &values(&"x".repeat(MAX_BYTES)), None, 1);
        assert!(recent.list("s", "t").is_empty());
        assert!(
            !format!(
                "{:?}",
                Recent {
                    values: values("max@example.com"),
                    rows: None,
                    at: 1
                }
            )
            .contains("example")
        );
    }
}
