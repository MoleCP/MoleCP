//! Named query tabs of the Data tab (`SavedQuery`): model and JSON coding only – the storage (setting
//! `dataQueries`, JSON data) belongs to the engine. The JSON keys are a stored format and must stay stable.
//! Temporary tabs (a query copied from the MCP activity log, "New Temporary Query") live only for the app run: [`save`]
//! never writes them; "Keep" turns one into a saved tab.

use std::collections::{BTreeMap, HashSet};

use serde::{Deserialize, Serialize};

/// Settings key of the map server → tabs.
pub const KEY: &str = "dataQueries";

/// A named query tab, saved per server.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SavedQuery {
    /// UUID string (stored ids may be upper case); new ids come from the caller (no randomness here).
    pub id: String,
    pub name: String,
    pub sql: String,
    /// Database (MySQL schema / PostgreSQL database) the query runs in; `None` = the login's default
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub database: Option<String>,
    /// Not saved – gone when the app quits (never in the stored map, see [`save`]).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub temporary: bool,
}

impl SavedQuery {
    pub fn new(id: &str, name: &str, sql: &str, database: Option<&str>) -> Self {
        Self {
            id: id.to_owned(),
            name: name.to_owned(),
            sql: sql.to_owned(),
            database: database.map(str::to_owned),
            temporary: false,
        }
    }
}

/// All tabs: server id → tabs.
pub type QueryMap = BTreeMap<String, Vec<SavedQuery>>;

/// Reads the stored map; unreadable data gives an empty map.
pub fn decode(data: &[u8]) -> QueryMap {
    serde_json::from_slice(data).unwrap_or_default()
}

pub fn encode(map: &QueryMap) -> Option<Vec<u8>> {
    serde_json::to_vec(map).ok()
}

/// Tabs of one server.
pub fn load(map: &QueryMap, server: &str) -> Vec<SavedQuery> {
    map.get(server).cloned().unwrap_or_default()
}

/// Stores the tabs of one server (an empty list removes the server). Temporary tabs are left out.
pub fn save(map: &mut QueryMap, queries: Vec<SavedQuery>, server: &str) {
    let queries: Vec<SavedQuery> = queries.into_iter().filter(|q| !q.temporary).collect();
    if queries.is_empty() {
        map.remove(server);
    } else {
        map.insert(server.to_owned(), queries);
    }
}

/// "Query 1", "Query 2", … – the first free number
pub fn new_name(existing: &[SavedQuery]) -> String {
    let names: HashSet<&str> = existing.iter().map(|q| q.name.as_str()).collect();
    let mut number = existing.len() + 1;
    while names.contains(format!("Query {number}").as_str()) {
        number += 1;
    }
    format!("Query {number}")
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn reads_stored_json() {
        let stored = br#"{"srv":[{"id":"E621E1F8-C36C-495A-93FC-0D357A3E6E5F","name":"A","sql":"SELECT 1","database":"shop"},{"id":"X","name":"B","sql":""}]}"#;
        let map = decode(stored);
        assert_eq!(map["srv"][0].database.as_deref(), Some("shop"));
        assert_eq!(map["srv"][1].database, None);
        assert!(decode(b"not json").is_empty());
    }

    #[test]
    fn temporary_tabs_are_never_stored() {
        let mut map = QueryMap::new();
        let mut temporary = SavedQuery::new("T", "From MCP", "SELECT 2", None);
        temporary.temporary = true;
        save(
            &mut map,
            vec![SavedQuery::new("A", "Kept", "SELECT 1", None), temporary.clone()],
            "srv",
        );
        assert_eq!(load(&map, "srv").len(), 1);
        assert!(!String::from_utf8(encode(&map).unwrap()).unwrap().contains("temporary"));
        // only temporary tabs: the server is removed (it opens with an empty tab next time)
        save(&mut map, vec![temporary], "srv");
        assert!(map.is_empty());
    }
}
