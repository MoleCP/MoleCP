//! State of the Data tab shared by all Data windows. Stored in the settings' `ui` map under these keys:
//! `dataQueries` (query tabs per server), `dataQueryTab` (chosen tab per server),
//! `dataHiddenColumns` ("server|table" / "server|query:<id>" → names), `dataFilterHistory` ("server|table" → last 10
//! filters that ran), `dataExportOptions`, `dataRowLimit`, `dataServer`.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Mutex, MutexGuard, PoisonError};

use molecp_sql::export::{self, ExportOptions};
use molecp_sql::saved::{self, QueryMap, SavedQuery};
use molecp_sql::table::TableQuery;
use serde_json::{Value, json};

use crate::access::TunnelInfo;

pub type Ui = BTreeMap<String, Value>;

pub const QUERY_TAB_KEY: &str = "dataQueryTab";
pub const HIDDEN_KEY: &str = "dataHiddenColumns";
pub const FILTER_HISTORY_KEY: &str = "dataFilterHistory";
pub const ROW_LIMIT_KEY: &str = "dataRowLimit";
pub const SERVER_KEY: &str = "dataServer";
pub const FILTER_HISTORY_LIMIT: usize = 10;

fn string_lists(ui: &Ui, key: &str) -> BTreeMap<String, Vec<String>> {
    ui.get(key)
        .and_then(|v| serde_json::from_value(v.clone()).ok())
        .unwrap_or_default()
}

fn set_string_lists(ui: &mut Ui, key: &str, map: &BTreeMap<String, Vec<String>>) {
    ui.insert(key.to_owned(), json!(map));
}

/// Query tabs of all servers.
pub fn query_map(ui: &Ui) -> QueryMap {
    ui.get(saved::KEY)
        .and_then(|v| serde_json::from_value(v.clone()).ok())
        .unwrap_or_default()
}

/// A tab "Query 1" without SQL (a server never has no tab).
pub fn empty_tab() -> SavedQuery {
    SavedQuery::new(&crate::ids::new_uuid(), "Query 1", "", None)
}

/// Tabs of a server; never empty.
pub fn queries(ui: &Ui, server: &str) -> Vec<SavedQuery> {
    let list = saved::load(&query_map(ui), server);
    if list.is_empty() { vec![empty_tab()] } else { list }
}

pub fn save_queries(ui: &mut Ui, server: &str, queries: Vec<SavedQuery>) {
    let mut map = query_map(ui);
    saved::save(&mut map, queries, server);
    ui.insert(saved::KEY.to_owned(), json!(map));
}

/// Databases that got another id because two connections were merged (ADR 0086): query tabs, hidden columns and filters
/// follow. Tabs join those the new id has; for one table the settings of the connection that stays win.
pub fn move_sources(ui: &mut Ui, moved: &BTreeMap<String, String>) {
    let mut map = query_map(ui);
    let taken: Vec<_> = moved
        .iter()
        .filter_map(|(old, new)| Some((new, map.remove(old)?)))
        .collect();
    if !taken.is_empty() {
        for (new, tabs) in taken {
            // an unused "Query 1" is no saved query
            let tabs = tabs.into_iter().filter(|t| !t.sql.trim().is_empty());
            map.entry(new.clone()).or_default().extend(tabs);
        }
        map.retain(|_, tabs| !tabs.is_empty());
        ui.insert(saved::KEY.to_owned(), json!(map));
    }
    for key in [HIDDEN_KEY, FILTER_HISTORY_KEY] {
        let mut lists = string_lists(ui, key);
        let taken: Vec<_> = lists
            .keys()
            .filter_map(|k| {
                let (source, rest) = k.split_once('|')?;
                Some((k.clone(), format!("{}|{rest}", moved.get(source)?)))
            })
            .collect();
        if taken.is_empty() {
            continue;
        }
        let values: Vec<_> = taken
            .into_iter()
            .filter_map(|(old, new)| Some((new, lists.remove(&old)?)))
            .collect();
        for (new, value) in values {
            lists.entry(new).or_insert(value);
        }
        set_string_lists(ui, key, &lists);
    }
}

/// Chosen query tab of a server (main window only).
pub fn query_tab(ui: &Ui, server: &str) -> Option<String> {
    ui.get(QUERY_TAB_KEY)?.get(server)?.as_str().map(str::to_owned)
}

pub fn set_query_tab(ui: &mut Ui, server: &str, id: Option<&str>) {
    let mut map: BTreeMap<String, String> = ui
        .get(QUERY_TAB_KEY)
        .and_then(|v| serde_json::from_value(v.clone()).ok())
        .unwrap_or_default();
    match id {
        Some(id) => map.insert(server.to_owned(), id.to_owned()),
        None => map.remove(server),
    };
    ui.insert(QUERY_TAB_KEY.to_owned(), json!(map));
}

/// Newest first, no duplicates, at most [`FILTER_HISTORY_LIMIT`].
pub fn remembered(filter: &str, list: &[String]) -> Vec<String> {
    std::iter::once(filter.to_owned())
        .chain(list.iter().filter(|f| f.as_str() != filter).cloned())
        .take(FILTER_HISTORY_LIMIT)
        .collect()
}

pub fn filters(ui: &Ui, key: &str) -> Vec<String> {
    string_lists(ui, FILTER_HISTORY_KEY).remove(key).unwrap_or_default()
}

/// A filter that ran without error; returns whether the history changed.
pub fn remember_filter(ui: &mut Ui, key: &str, filter: &str) -> bool {
    let text = molecp_sql::text::trim_ws_nl(filter);
    if text.is_empty() {
        return false;
    }
    let mut map = string_lists(ui, FILTER_HISTORY_KEY);
    let list = remembered(text, map.get(key).map_or(&[][..], Vec::as_slice));
    if map.get(key) == Some(&list) {
        return false;
    }
    map.insert(key.to_owned(), list);
    set_string_lists(ui, FILTER_HISTORY_KEY, &map);
    true
}

pub fn clear_filters(ui: &mut Ui, key: &str) {
    let mut map = string_lists(ui, FILTER_HISTORY_KEY);
    if map.remove(key).is_some() {
        set_string_lists(ui, FILTER_HISTORY_KEY, &map);
    }
}

pub fn hidden(ui: &Ui, key: &str) -> BTreeSet<String> {
    string_lists(ui, HIDDEN_KEY)
        .remove(key)
        .unwrap_or_default()
        .into_iter()
        .collect()
}

pub fn set_hidden(ui: &mut Ui, key: &str, names: &BTreeSet<String>) {
    let mut map = string_lists(ui, HIDDEN_KEY);
    if names.is_empty() {
        map.remove(key);
    } else {
        map.insert(key.to_owned(), names.iter().cloned().collect());
    }
    set_string_lists(ui, HIDDEN_KEY, &map);
}

/// Row limit of the Data grid / Query tab (default 100, 1…100 000).
pub fn row_limit(ui: &Ui) -> i64 {
    ui.get(ROW_LIMIT_KEY)
        .and_then(Value::as_i64)
        .unwrap_or(TableQuery::DEFAULT_LIMIT)
        .clamp(1, TableQuery::MAX_LIMIT)
}

pub fn set_row_limit(ui: &mut Ui, limit: i64) {
    ui.insert(ROW_LIMIT_KEY.to_owned(), json!(limit.clamp(1, TableQuery::MAX_LIMIT)));
}

pub fn data_server(ui: &Ui) -> Option<String> {
    ui.get(SERVER_KEY)?.as_str().map(str::to_owned)
}

pub fn set_data_server(ui: &mut Ui, server: Option<&str>) {
    match server {
        Some(id) => ui.insert(SERVER_KEY.to_owned(), json!(id)),
        None => ui.remove(SERVER_KEY),
    };
}

pub fn export_options(ui: &Ui) -> ExportOptions {
    ui.get(export::OPTIONS_KEY)
        .and_then(|v| serde_json::to_vec(v).ok())
        .map_or_else(ExportOptions::default, |data| ExportOptions::from_json(&data))
}

pub fn set_export_options(ui: &mut Ui, options: &ExportOptions) {
    if let Some(value) = options
        .to_json()
        .and_then(|data| serde_json::from_slice::<Value>(&data).ok())
    {
        ui.insert(export::OPTIONS_KEY.to_owned(), value);
    }
}

/// Query tabs with delayed saving while typing (0.6 s after the last change; the app calls [`DataStore::flush`]
/// from a timer and at quit). Name/database changes, inserts and removals are saved right away. Temporary tabs stay
/// in memory only (`saved::save` leaves them out) – they last until the app quits.
pub struct DataStore<'a> {
    app: &'a dyn TunnelInfo,
    tabs: Mutex<BTreeMap<String, Vec<SavedQuery>>>,
    pending: Mutex<BTreeSet<String>>,
}

impl std::fmt::Debug for DataStore<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("DataStore")
    }
}

fn locked<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

impl<'a> DataStore<'a> {
    pub fn new(app: &'a dyn TunnelInfo) -> Self {
        Self {
            app,
            tabs: Mutex::new(BTreeMap::new()),
            pending: Mutex::new(BTreeSet::new()),
        }
    }

    /// Tabs of a server, loaded on first use; never empty.
    pub fn queries(&self, server: &str) -> Vec<SavedQuery> {
        let mut tabs = locked(&self.tabs);
        tabs.entry(server.to_owned())
            .or_insert_with(|| queries(&self.app.settings().ui, server))
            .clone()
    }

    fn store(&self, server: &str, list: Vec<SavedQuery>, now: bool) {
        locked(&self.tabs).insert(server.to_owned(), list);
        locked(&self.pending).insert(server.to_owned());
        if now {
            self.flush();
        }
    }

    pub fn update(&self, server: &str, id: &str, now: bool, change: impl FnOnce(&mut SavedQuery)) {
        let mut list = self.queries(server);
        let Some(query) = list.iter_mut().find(|q| q.id == id) else {
            return;
        };
        let before = query.clone();
        change(query);
        if *query == before {
            return;
        }
        let immediate = now
            || query.name != before.name
            || query.database != before.database
            || query.temporary != before.temporary;
        self.store(server, list, immediate);
    }

    /// Inserts after the tab `after` (or at the end).
    pub fn insert(&self, server: &str, query: SavedQuery, after: Option<&str>) {
        let mut list = self.queries(server);
        let index = after
            .and_then(|id| list.iter().position(|q| q.id == id))
            .map_or(list.len(), |i| i + 1);
        list.insert(index, query);
        self.store(server, list, true);
    }

    pub fn remove(&self, server: &str, id: &str) {
        let mut list: Vec<SavedQuery> = self.queries(server).into_iter().filter(|q| q.id != id).collect();
        if list.is_empty() {
            list.push(empty_tab());
        }
        self.store(server, list, true);
        self.app
            .update_settings(&mut |s| set_hidden(&mut s.ui, &format!("{server}|query:{id}"), &BTreeSet::new()));
    }

    /// Writes pending tab changes.
    pub fn flush(&self) {
        let pending: Vec<String> = std::mem::take(&mut *locked(&self.pending)).into_iter().collect();
        if pending.is_empty() {
            return;
        }
        let tabs = locked(&self.tabs).clone();
        self.app.update_settings(&mut |s| {
            for server in &pending {
                if let Some(list) = tabs.get(server) {
                    save_queries(&mut s.ui, server, list.clone());
                }
            }
        });
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn merged_connections() {
        let mut ui = Ui::new();
        let tab = |id: &str, sql: &str| SavedQuery::new(id, id, sql, None);
        save_queries(&mut ui, "a", vec![tab("1", "SELECT 1")]);
        save_queries(&mut ui, "b", vec![tab("2", "SELECT 2"), tab("3", " ")]);
        remember_filter(&mut ui, "a|t", "x = 1");
        remember_filter(&mut ui, "b|t", "x = 2");
        remember_filter(&mut ui, "b/pg|t", "x = 3");
        let moved = BTreeMap::from([("b".into(), "a".into()), ("b/pg".into(), "a/pg-2".into())]);
        move_sources(&mut ui, &moved);
        let ids: Vec<_> = queries(&ui, "a").into_iter().map(|q| q.id).collect();
        assert_eq!(ids, ["1", "2"]);
        assert!(ui["dataQueries"].get("b").is_none());
        assert_eq!(filters(&ui, "a|t"), ["x = 1"]);
        assert_eq!(filters(&ui, "a/pg-2|t"), ["x = 3"]);
        assert!(filters(&ui, "b|t").is_empty());
    }

    #[test]
    fn ui_map_round_trips() {
        let mut ui = Ui::new();
        assert_eq!(queries(&ui, "a")[0].name, "Query 1");
        save_queries(
            &mut ui,
            "a",
            vec![SavedQuery::new("ID1", "Orders", "SELECT 1", Some("db"))],
        );
        assert_eq!(queries(&ui, "a")[0].sql, "SELECT 1");
        // stored as JSON objects with camelCase keys
        assert_eq!(ui["dataQueries"]["a"][0]["database"], "db");
        set_query_tab(&mut ui, "a", Some("ID1"));
        assert_eq!(query_tab(&ui, "a").as_deref(), Some("ID1"));
        for f in ["x = 1", "y = 2", "x = 1"] {
            remember_filter(&mut ui, "a|db.t", f);
        }
        assert_eq!(filters(&ui, "a|db.t"), vec!["x = 1", "y = 2"]);
        assert!(!remember_filter(&mut ui, "a|db.t", "  "));
        for i in 0..12 {
            remember_filter(&mut ui, "k", &format!("id = {i}"));
        }
        assert_eq!(filters(&ui, "k").len(), 10);
        assert_eq!(filters(&ui, "k")[0], "id = 11");
        clear_filters(&mut ui, "k");
        assert!(filters(&ui, "k").is_empty());
        set_hidden(&mut ui, "a|db.t", &BTreeSet::from(["b".to_owned(), "a".to_owned()]));
        assert_eq!(ui["dataHiddenColumns"]["a|db.t"], json!(["a", "b"]));
        set_hidden(&mut ui, "a|db.t", &BTreeSet::new());
        assert!(hidden(&ui, "a|db.t").is_empty());
        assert_eq!(row_limit(&ui), 100);
        set_row_limit(&mut ui, 999_999);
        assert_eq!(row_limit(&ui), 100_000);
        set_data_server(&mut ui, Some("a"));
        assert_eq!(data_server(&ui).as_deref(), Some("a"));
        let mut options = export_options(&ui);
        options.header = false;
        set_export_options(&mut ui, &options);
        assert!(!export_options(&ui).header);
    }
}
