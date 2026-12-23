//! Results the engine keeps for a while (`resultId`): quick filters on binary columns, "Open n Rows in Query" and the
//! export sheet work on the rows as the grid shows them, and "export all rows" runs the same statement again. Only
//! the newest results stay – a page can hold 100 000 rows, so the cache is capped by entries and by cells.

use std::collections::VecDeque;
use std::sync::Arc;

use molecp_core::models::DatabaseEngine;
use molecp_data::browser::ExportSource;
use molecp_sql::kind::ColumnKind;
use molecp_sql::tabular::TabularResult;

/// One kept result.
#[derive(Debug, Clone)]
pub struct KeptResult {
    pub server: String,
    pub engine: DatabaseEngine,
    /// As the grid shows it (binary columns as UUID / 0x…).
    pub result: TabularResult,
    pub kinds: Vec<ColumnKind>,
    /// What "export all rows" runs again.
    pub source: ExportSource,
}

impl KeptResult {
    fn cells(&self) -> usize {
        self.result
            .rows
            .len()
            .saturating_mul(self.result.columns.len().max(1))
            .max(1)
    }
}

/// Newest results by id; the oldest go first when there are more than `max_entries` or `max_cells` in total (the
/// newest result always stays, however big).
#[derive(Debug)]
pub struct ResultCache {
    entries: VecDeque<(String, Arc<KeptResult>)>,
    cells: usize,
    next: u64,
    max_entries: usize,
    max_cells: usize,
}

impl Default for ResultCache {
    fn default() -> Self {
        Self::new(96, 6_000_000) // several tabs per window hold a result each (ADR 0075)
    }
}

impl ResultCache {
    pub fn new(max_entries: usize, max_cells: usize) -> Self {
        Self {
            entries: VecDeque::new(),
            cells: 0,
            next: 0,
            max_entries: max_entries.max(1),
            max_cells,
        }
    }

    /// Keeps a result and returns its id.
    pub fn insert(&mut self, result: KeptResult) -> String {
        self.next += 1;
        let id = format!("r{}", self.next);
        self.cells += result.cells();
        self.entries.push_back((id.clone(), Arc::new(result)));
        while self.entries.len() > 1 && (self.entries.len() > self.max_entries || self.cells > self.max_cells) {
            if let Some((_, old)) = self.entries.pop_front() {
                self.cells -= old.cells();
            }
        }
        id
    }

    pub fn get(&self, id: &str) -> Option<Arc<KeptResult>> {
        self.entries
            .iter()
            .find(|(key, _)| key == id)
            .map(|(_, r)| Arc::clone(r))
    }

    #[cfg(test)]
    fn len(&self) -> usize {
        self.entries.len()
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    fn kept(rows: usize, columns: usize) -> KeptResult {
        let names = (0..columns).map(|i| format!("c{i}")).collect();
        let data = (0..rows)
            .map(|r| (0..columns).map(|c| Some(format!("{r}/{c}"))).collect())
            .collect();
        KeptResult {
            server: "s".into(),
            engine: DatabaseEngine::Mysql,
            result: TabularResult::new(names, data),
            kinds: vec![ColumnKind::Text; columns],
            source: ExportSource::Query {
                sql: "SELECT 1".into(),
                database: None,
            },
        }
    }

    #[test]
    fn evicts_oldest_by_count() {
        let mut cache = ResultCache::new(3, usize::MAX);
        let ids: Vec<String> = (0..5).map(|_| cache.insert(kept(1, 1))).collect();
        assert_eq!(cache.len(), 3);
        assert!(cache.get(&ids[0]).is_none() && cache.get(&ids[1]).is_none());
        assert!(ids[2..].iter().all(|id| cache.get(id).is_some()));
        assert_ne!(ids[3], ids[4]);
    }

    #[test]
    fn evicts_by_cells_but_keeps_the_newest() {
        let mut cache = ResultCache::new(10, 100);
        let small = cache.insert(kept(5, 4)); // 20 cells
        let medium = cache.insert(kept(10, 6)); // 60 cells → 80
        assert!(cache.get(&small).is_some());
        let big = cache.insert(kept(30, 1)); // 30 → 110 > 100: the oldest goes
        assert!(cache.get(&small).is_none());
        assert!(cache.get(&medium).is_some() && cache.get(&big).is_some());
        let huge = cache.insert(kept(1000, 10)); // alone above the cap – still kept
        assert_eq!(cache.len(), 1);
        assert_eq!(cache.get(&huge).unwrap().result.rows.len(), 1000);
        // an empty result counts as one cell
        let empty = cache.insert(kept(0, 0));
        assert!(cache.get(&empty).is_some());
        assert!(cache.get("r999").is_none());
    }
}
