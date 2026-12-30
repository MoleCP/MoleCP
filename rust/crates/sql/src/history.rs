//! Query history of the Query tab (ADR 0079), pure part: what is kept of a run the user started, collapsing of
//! repeated statements, caps, expiry and the file format. The file itself belongs to `molecp_data::query_history`.
//!
//! Statements may hold personal data (a customer's address in a WHERE), so an entry has the statement and the outcome
//! as numbers only – never rows and never the server's error text (it repeats values).

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

/// Most days an entry is kept without another run (setting `queryHistoryDays`).
pub const MAX_DAYS: u32 = 365;
/// Entries per database.
pub const PER_SOURCE: usize = 200;
/// A longer statement (bytes) is not kept – a generated `IN (…)` list of thousands of ids is no history entry.
pub const MAX_STATEMENT: usize = 64 * 1024;
/// Statement bytes of all databases together; the oldest entries go first.
pub const MAX_TOTAL: usize = 8 * 1024 * 1024;
const VERSION: u32 = 1;
const DAY_MS: i64 = 24 * 60 * 60 * 1000;

/// One statement with its last run.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Entry {
    pub id: String,
    /// Last run, Unix ms.
    pub at: i64,
    /// As the user wrote it, with the `SET @…` statements it used.
    pub sql: String,
    /// The database chosen in the tab; `None` = the login's default.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub database: Option<String>,
    /// Shown rows; `None` = the server reported an error.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rows: Option<u64>,
    /// More rows than the limit existed.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub more: bool,
    pub ms: u64,
}

impl std::fmt::Debug for Entry {
    /// Without the statement – it must not reach a log through `{:?}`.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Entry")
            .field("id", &self.id)
            .field("at", &self.at)
            .finish_non_exhaustive()
    }
}

/// Database source id → entries, newest first.
pub type History = BTreeMap<String, Vec<Entry>>;

#[derive(Serialize, Deserialize)]
struct File {
    version: u32,
    sources: History,
}

/// `None` = not a history file of this version: the caller must not overwrite it with an empty one.
pub fn decode(text: &str) -> Option<History> {
    let file: File = serde_json::from_str(text).ok()?;
    (file.version == VERSION).then_some(file.sources)
}

pub fn encode(history: &History) -> Option<String> {
    serde_json::to_string(&File {
        version: VERSION,
        sources: history.clone(),
    })
    .ok()
}

/// The setting's value in its range.
pub fn retention_days(days: u32) -> u32 {
    days.clamp(1, MAX_DAYS)
}

/// Adds a run at the top. The same statement on the same database (line breaks and spaces at its ends aside) replaces
/// its older entry. Returns whether the history changed.
pub fn record(history: &mut History, source: &str, entry: Entry) -> bool {
    let entry = Entry {
        sql: entry.sql.trim().to_owned(),
        ..entry
    };
    if entry.sql.is_empty() || entry.sql.len() > MAX_STATEMENT {
        return false;
    }
    let list = history.entry(source.to_owned()).or_default();
    list.retain(|e| e.sql != entry.sql || e.database != entry.database);
    list.insert(0, entry);
    list.truncate(PER_SOURCE);
    let mut total: usize = history.values().flatten().map(|e| e.sql.len()).sum();
    while total > MAX_TOTAL {
        let Some(list) = history
            .values_mut()
            .filter(|l| !l.is_empty())
            .min_by_key(|l| l.last().map_or(i64::MAX, |e| e.at))
        else {
            break;
        };
        total -= list.pop().map_or(0, |e| e.sql.len());
    }
    history.retain(|_, l| !l.is_empty());
    true
}

/// Drops entries whose last run is older than `days`; returns whether something went.
pub fn expire(history: &mut History, now: i64, days: u32) -> bool {
    let oldest = now - i64::from(retention_days(days)) * DAY_MS;
    let count = |h: &History| h.values().map(Vec::len).sum::<usize>();
    let before = count(history);
    for list in history.values_mut() {
        list.retain(|e| e.at >= oldest);
    }
    history.retain(|_, l| !l.is_empty());
    before != count(history)
}

pub fn remove(history: &mut History, source: &str, id: &str) -> bool {
    let Some(list) = history.get_mut(source) else {
        return false;
    };
    let before = list.len();
    list.retain(|e| e.id != id);
    let changed = list.len() != before;
    if list.is_empty() {
        history.remove(source);
    }
    changed
}

/// Renamed connections (old → new name) keep their history. Ids are `<connection>[/<module>]`, for MCP servers with
/// `mcp:` in front (ADR 0031, 0036).
pub fn rename(history: &mut History, renames: &BTreeMap<String, String>) -> bool {
    let mut changed = false;
    *history = std::mem::take(history)
        .into_iter()
        .map(|(id, list)| {
            let (prefix, rest) = id.strip_prefix("mcp:").map_or(("", id.as_str()), |r| ("mcp:", r));
            let (server, module) = rest.split_once('/').map_or((rest, None), |(s, m)| (s, Some(m)));
            let Some(new) = renames.get(server) else {
                return (id, list);
            };
            changed = true;
            let module = module.map_or(String::new(), |m| format!("/{m}"));
            (format!("{prefix}{new}{module}"), list)
        })
        .collect();
    changed
}

/// Databases that got another id because two connections were merged (ADR 0086): their statements join the ones the new id
/// has already, newest first, the same statement once.
pub fn move_sources(history: &mut History, moved: &BTreeMap<String, String>) -> bool {
    // all out first: an id can be the target of one move and the source of another
    let taken: Vec<_> = moved
        .iter()
        .filter_map(|(old, new)| Some((new, history.remove(old)?)))
        .collect();
    let changed = !taken.is_empty();
    for (new, entries) in taken {
        let list = history.entry(new.clone()).or_default();
        list.extend(entries);
        list.sort_by_key(|e| std::cmp::Reverse(e.at));
        let mut seen = std::collections::HashSet::new();
        list.retain(|e| seen.insert((e.sql.clone(), e.database.clone())));
        list.truncate(PER_SOURCE);
    }
    changed
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    fn entry(id: &str, at: i64, sql: &str) -> Entry {
        Entry {
            id: id.into(),
            at,
            sql: sql.into(),
            database: None,
            rows: Some(1),
            more: false,
            ms: 5,
        }
    }

    #[test]
    fn caps() {
        let mut h = History::new();
        for i in 0..250 {
            record(&mut h, "a", entry(&i.to_string(), i, &format!("SELECT {i}")));
        }
        assert_eq!(h["a"].len(), PER_SOURCE);
        assert_eq!(h["a"][0].sql, "SELECT 249");
        assert!(!record(&mut h, "a", entry("x", 1, &"x".repeat(MAX_STATEMENT + 1))));
        // total size: the oldest entry over all databases goes first
        let mut h = History::new();
        record(&mut h, "old", entry("o", 0, "SELECT 1"));
        for s in 0..2 {
            for i in 0..70 {
                let sql = format!("{}{}", s * 100 + i, "x".repeat(MAX_STATEMENT - 3));
                record(&mut h, &format!("s{s}"), entry("x", 1 + s * 100 + i, &sql));
            }
        }
        assert!(!h.contains_key("old"));
        assert!(h.values().flatten().map(|e| e.sql.len()).sum::<usize>() <= MAX_TOTAL);
        assert_eq!(h["s1"].len(), 70);
    }

    #[test]
    fn merged_connections() {
        let mut h = History::new();
        record(&mut h, "a", entry("1", 1, "SELECT 1"));
        record(&mut h, "a", entry("2", 5, "SELECT 2"));
        record(&mut h, "b", entry("3", 3, "SELECT 2"));
        record(&mut h, "b", entry("4", 4, "SELECT 3"));
        assert!(move_sources(&mut h, &BTreeMap::from([("b".into(), "a".into())])));
        let sql: Vec<_> = h["a"].iter().map(|e| e.sql.as_str()).collect();
        assert_eq!(sql, ["SELECT 2", "SELECT 3", "SELECT 1"]);
        assert!(!h.contains_key("b"));
        assert!(!move_sources(&mut h, &BTreeMap::from([("b".into(), "a".into())])));
    }

    #[test]
    fn renamed_connections() {
        let mut h = History::new();
        for id in ["shop", "shop/pg", "mcp:shop/data", "shop2"] {
            record(&mut h, id, entry("1", 1, "SELECT 1"));
        }
        assert!(rename(&mut h, &BTreeMap::from([("shop".into(), "store".into())])));
        assert_eq!(
            h.keys().map(String::as_str).collect::<Vec<_>>(),
            ["mcp:store/data", "shop2", "store", "store/pg"]
        );
        assert!(!rename(&mut h, &BTreeMap::new()));
    }
}
