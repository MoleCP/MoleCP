//! "Asked, but not explained" (ADR 0084), pure part: which words of a `find_data` search no glossary term explains, what
//! is kept of such a search, expiry, the list the Glossary page shows and the file format. The file itself belongs to
//! `molecp_data::glossary_gaps`.
//!
//! Every search is kept on its own and the list is computed from them: the counts always cover exactly the chosen days,
//! and a word is gone as soon as any glossary file explains it – also a file a colleague changed.

use std::collections::BTreeMap;

use molecp_core::text::trim_blank;
use serde::{Deserialize, Serialize};

use crate::files::privacy_findings;
use crate::glossary::GlossaryEntry;
use crate::search::{Source, tokens};

pub const DEFAULT_DAYS: u32 = 30;
/// Most days a search is kept (setting `glossaryGapDays`).
pub const MAX_DAYS: u32 = 365;
/// Searches kept; the oldest go first.
pub const MAX_SEARCHES: usize = 2000;
/// Characters kept of a search text.
pub const MAX_TEXT: usize = 200;
/// Tables remembered per search – an assistant that reads a whole schema says nothing about the word.
pub const MAX_TABLES: usize = 10;
const MAX_WORDS: usize = 12;
const MAX_IGNORED: usize = 1000;
/// Search texts shown per word.
const SHOWN_TEXTS: usize = 3;
const VERSION: u32 = 1;
const DAY_MS: i64 = 24 * 60 * 60 * 1000;

/// Words of questions that need no explanation (periods, counting, the database itself) – English and German like the
/// stop words of the search.
const GENERIC: &[&str] = &[
    "about",
    "all",
    "alle",
    "amount",
    "anzahl",
    "average",
    "avg",
    "between",
    "column",
    "columns",
    "compare",
    "count",
    "current",
    "daily",
    "data",
    "database",
    "date",
    "daten",
    "datenbank",
    "datum",
    "day",
    "days",
    "durchschnitt",
    "first",
    "gestern",
    "group",
    "have",
    "heute",
    "info",
    "jahr",
    "jahre",
    "last",
    "latest",
    "letzte",
    "letzten",
    "letzter",
    "liste",
    "max",
    "min",
    "monat",
    "monate",
    "month",
    "monthly",
    "months",
    "nach",
    "name",
    "names",
    "new",
    "not",
    "number",
    "over",
    "overview",
    "pro",
    "quartal",
    "quarter",
    "query",
    "schema",
    "since",
    "spalte",
    "sql",
    "sum",
    "summe",
    "tabelle",
    "tabellen",
    "table",
    "tables",
    "tag",
    "tage",
    "than",
    "their",
    "time",
    "today",
    "top",
    "total",
    "type",
    "value",
    "values",
    "week",
    "weekly",
    "weeks",
    "wert",
    "werte",
    "when",
    "who",
    "woche",
    "wochen",
    "year",
    "yearly",
    "years",
    "yesterday",
    "zeige",
    "zeit",
    "january",
    "february",
    "march",
    "april",
    "may",
    "june",
    "july",
    "august",
    "september",
    "october",
    "november",
    "december",
    "januar",
    "februar",
    "märz",
    "mai",
    "juni",
    "juli",
    "oktober",
    "dezember",
];

/// A word no glossary term explains.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Missing {
    /// As it was asked ("MRR"); compared in lower case.
    pub word: String,
    /// Tables whose name contains the word.
    #[serde(default)]
    pub tables: u32,
}

/// One search with unexplained words.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Search {
    pub id: String,
    /// Unix ms.
    pub at: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub client: Option<String>,
    pub text: String,
    pub words: Vec<Missing>,
    /// Tables the assistant read before its next search (`schema.table`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tables: Vec<String>,
}

impl std::fmt::Debug for Search {
    /// Without the text – it must not reach a log through `{:?}`.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Search")
            .field("id", &self.id)
            .field("at", &self.at)
            .finish_non_exhaustive()
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Gaps {
    /// Oldest first.
    pub searches: Vec<Search>,
    /// Words the user does not want to see (lower case) – without expiry.
    pub ignored: Vec<String>,
}

impl Gaps {
    pub fn is_empty(&self) -> bool {
        self.searches.is_empty() && self.ignored.is_empty()
    }
}

#[derive(Serialize, Deserialize)]
struct File {
    version: u32,
    searches: Vec<Search>,
    #[serde(default)]
    ignored: Vec<String>,
}

/// `None` = not a file of this version: the caller must not overwrite it with an empty one.
pub fn decode(text: &str) -> Option<Gaps> {
    let file: File = serde_json::from_str(text).ok()?;
    (file.version == VERSION).then_some(Gaps {
        searches: file.searches,
        ignored: file.ignored,
    })
}

pub fn encode(gaps: &Gaps) -> Option<String> {
    serde_json::to_string(&File {
        version: VERSION,
        searches: gaps.searches.clone(),
        ignored: gaps.ignored.clone(),
    })
    .ok()
}

/// The setting's value in its range.
pub fn retention_days(days: u32) -> u32 {
    days.clamp(1, MAX_DAYS)
}

fn has(text: &str, word: &str) -> bool {
    text.to_lowercase().contains(word)
}

/// Does the term say something about this word? Its instructions and group do not count: a rule that merely mentions a
/// word is no explanation of it.
fn explains(entry: &GlossaryEntry, word: &str) -> bool {
    has(&entry.term, word)
        || has(&entry.aliases, word)
        || has(&entry.description, word)
        || entry.table_list().iter().any(|t| has(t, word))
        || entry
            .columns
            .iter()
            .any(|c| has(&c.name, word) || has(&c.description, word))
}

/// A table or column of exactly this name (singular or plural) explains itself.
fn names_itself(name: &str, word: &str) -> bool {
    let name = name.to_lowercase();
    name == word || name.strip_suffix('s') == Some(word) || word.strip_suffix('s') == Some(name.as_str())
}

/// The word as it was typed – `tokens` gives lower case.
fn as_typed(text: &str, word: &str) -> String {
    text.split(|c: char| !c.is_alphanumeric() && c != '_')
        .find(|w| w.to_lowercase() == word)
        .unwrap_or(word)
        .to_owned()
}

/// Words of a search that neither a glossary term nor a table or column of that name explains. `sources` = the ones the
/// search looked at. Empty for a text that seems to contain personal data or secrets: nothing of it is kept.
pub fn missing(text: &str, glossary: &[GlossaryEntry], sources: &[Source]) -> Vec<Missing> {
    if !privacy_findings(text).is_empty() {
        return Vec::new();
    }
    let searched: Vec<&Source> = sources.iter().filter(|s| !s.explicit).collect();
    let terms: Vec<&GlossaryEntry> = glossary
        .iter()
        .filter(|e| e.applies_to(searched.iter().map(|s| s.key())))
        .collect();
    let tables = || {
        searched
            .iter()
            .filter(|s| s.usable())
            .filter_map(|s| s.catalog.as_ref())
            .flat_map(|c| &c.tables)
    };
    tokens(text)
        .into_iter()
        // numbers and ids are values, not words
        .filter(|w| w.chars().count() >= 3 && !w.chars().any(char::is_numeric) && !GENERIC.contains(&w.as_str()))
        .filter(|w| !terms.iter().any(|e| explains(e, w)))
        .filter(|w| !tables().any(|t| names_itself(&t.name, w) || t.columns.iter().any(|c| names_itself(&c.name, w))))
        .take(MAX_WORDS)
        .map(|word| {
            // the same table on several servers is one table
            let mut names: Vec<String> = tables()
                .filter(|t| has(&t.name, &word))
                .map(|t| t.qualified_name().to_lowercase())
                .collect();
            names.sort();
            names.dedup();
            Missing {
                word: as_typed(text, &word),
                tables: u32::try_from(names.len()).unwrap_or(u32::MAX),
            }
        })
        .collect()
}

pub fn record(gaps: &mut Gaps, search: Search) {
    let mut text: String = trim_blank(&search.text).chars().take(MAX_TEXT).collect();
    if text.len() < trim_blank(&search.text).len() {
        text.push('…');
    }
    gaps.searches.push(Search { text, ..search });
    let extra = gaps.searches.len().saturating_sub(MAX_SEARCHES);
    gaps.searches.drain(..extra);
}

/// The assistant read this table after the search; returns whether that is new.
pub fn read_table(gaps: &mut Gaps, search: &str, table: &str) -> bool {
    let Some(found) = gaps.searches.iter_mut().find(|s| s.id == search) else {
        return false;
    };
    if found.tables.len() >= MAX_TABLES || found.tables.iter().any(|t| t.eq_ignore_ascii_case(table)) {
        return false;
    }
    found.tables.push(table.to_owned());
    true
}

/// Drops searches older than `days`; returns whether something went.
pub fn expire(gaps: &mut Gaps, now: i64, days: u32) -> bool {
    let oldest = now - i64::from(retention_days(days)) * DAY_MS;
    let before = gaps.searches.len();
    gaps.searches.retain(|s| s.at >= oldest);
    before != gaps.searches.len()
}

/// Hides a word or shows it again; returns whether something changed.
pub fn set_ignored(gaps: &mut Gaps, word: &str, ignored: bool) -> bool {
    let word = trim_blank(word).to_lowercase();
    let known = gaps.ignored.contains(&word);
    if word.is_empty() || known == ignored || (ignored && gaps.ignored.len() >= MAX_IGNORED) {
        return false;
    }
    if ignored {
        gaps.ignored.push(word);
    } else {
        gaps.ignored.retain(|w| *w != word);
    }
    true
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct TableUse {
    pub name: String,
    /// Searches after which it was read.
    pub count: usize,
}

/// One row of the list.
#[derive(Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Word {
    pub word: String,
    pub count: usize,
    /// Last search, Unix ms, and who asked.
    pub at: i64,
    pub client: Option<String>,
    /// Search texts, newest first.
    pub texts: Vec<String>,
    /// Tables with the word in their name, in the last search.
    pub named_tables: u32,
    /// Read after these searches, most often first.
    pub tables: Vec<TableUse>,
    /// A term this word probably belongs to as an alias.
    pub guess: Option<String>,
}

impl std::fmt::Debug for Word {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Word")
            .field("count", &self.count)
            .finish_non_exhaustive()
    }
}

/// "KPIs" and "KPI", "Rechnungen" and "Rechnung": the same beginning and a short ending.
fn same_stem(a: &str, b: &str) -> bool {
    let (short, long) = if a.len() <= b.len() { (a, b) } else { (b, a) };
    let Some(ending) = long.strip_prefix(short) else {
        return false;
    };
    let length = short.chars().count();
    (length >= 3 && ending == "s") || (length >= 4 && ending.chars().count() <= 2)
}

/// The term a word may be an alias of: one that has the word in another form, else the only one whose table the
/// assistants read most often after searching for it.
fn guess(word: &str, tables: &[TableUse], glossary: &[GlossaryEntry]) -> Option<String> {
    let similar = glossary.iter().find(|e| {
        std::iter::once(e.term.as_str())
            .chain(std::iter::once(e.aliases.as_str()))
            .flat_map(tokens)
            .any(|t| same_stem(&t, word))
    });
    if let Some(entry) = similar {
        return Some(entry.term.clone());
    }
    let most = tables.first()?;
    let mut naming = glossary
        .iter()
        .filter(|e| e.table_list().iter().any(|t| t.eq_ignore_ascii_case(&most.name)));
    match (naming.next(), naming.next()) {
        (Some(only), None) => Some(only.term.clone()),
        _ => None,
    }
}

/// The unexplained words, most asked first. `glossary` = the terms of every glossary file as they are now, whatever they
/// are limited to: a word that is explained for one database is not offered as a new term.
pub fn words(gaps: &Gaps, glossary: &[GlossaryEntry]) -> Vec<Word> {
    let mut found: BTreeMap<String, Vec<(&Search, &Missing)>> = BTreeMap::new();
    for search in gaps.searches.iter().rev() {
        for missing in &search.words {
            found
                .entry(missing.word.to_lowercase())
                .or_default()
                .push((search, missing));
        }
    }
    let mut list: Vec<Word> = found
        .into_iter()
        .filter(|(word, _)| !gaps.ignored.contains(word) && !glossary.iter().any(|e| explains(e, word)))
        .filter_map(|(word, hits)| {
            let (last, missing) = *hits.first()?;
            let mut texts: Vec<String> = Vec::new();
            let mut tables: Vec<TableUse> = Vec::new();
            for (search, _) in &hits {
                if texts.len() < SHOWN_TEXTS && !texts.contains(&search.text) {
                    texts.push(search.text.clone());
                }
                for name in &search.tables {
                    match tables.iter_mut().find(|t| t.name.eq_ignore_ascii_case(name)) {
                        Some(table) => table.count += 1,
                        None => tables.push(TableUse {
                            name: name.clone(),
                            count: 1,
                        }),
                    }
                }
            }
            tables.sort_by(|a, b| b.count.cmp(&a.count));
            Some(Word {
                guess: guess(&word, &tables, glossary),
                word: missing.word.clone(),
                count: hits.len(),
                at: last.at,
                client: last.client.clone(),
                texts,
                named_tables: missing.tables,
                tables,
            })
        })
        .collect();
    list.sort_by(|a, b| b.count.cmp(&a.count).then(b.at.cmp(&a.at)));
    list
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use crate::catalog::{CatalogColumn, CatalogTable, ServerSchema, Timestamp};
    use crate::glossary::GlossaryTable;

    fn term(term: &str, aliases: &str, tables: &[&str]) -> GlossaryEntry {
        GlossaryEntry {
            term: term.into(),
            aliases: aliases.into(),
            tables: tables.iter().map(|t| GlossaryTable::unbound(*t)).collect(),
            ..GlossaryEntry::default()
        }
    }

    fn source(id: &str, explicit: bool, tables: &[(&str, &[&str])]) -> Source {
        Source {
            id: id.into(),
            status: "connected".into(),
            explicit,
            engine: "MySQL".into(),
            module: None,
            catalog: Some(ServerSchema {
                server: id.into(),
                updated: Timestamp(0),
                access: true,
                error: None,
                engine: None,
                tables: tables
                    .iter()
                    .map(|(name, columns)| CatalogTable {
                        schema: "shop".into(),
                        name: (*name).into(),
                        comment: None,
                        rows: None,
                        view: None,
                        columns: columns
                            .iter()
                            .map(|c| CatalogColumn {
                                name: (*c).into(),
                                kind: "int".into(),
                                comment: None,
                            })
                            .collect(),
                    })
                    .collect(),
            }),
        }
    }

    fn search(id: &str, at: i64, words: &[&str], tables: &[&str]) -> Search {
        Search {
            id: id.into(),
            at,
            client: Some("Claude Code".into()),
            text: format!("{} per month", words.join(" ")),
            words: words
                .iter()
                .map(|w| Missing {
                    word: (*w).into(),
                    tables: 0,
                })
                .collect(),
            tables: tables.iter().map(|t| (*t).into()).collect(),
        }
    }

    #[test]
    fn unexplained_words() {
        let sources = [
            source(
                "a",
                false,
                &[("orders", &["plan"]), ("trial_events", &[]), ("trial_mails", &[])],
            ),
            source("b", false, &[("Trial_Events", &[])]),
            source("hidden", true, &[("churn", &[])]),
        ];
        let mut rule = term("Test data", "", &[]);
        rule.instructions = "Never count refunds".into();
        let mut scoped = term("Winback", "", &[]);
        scoped.scopes = vec!["other".into()];
        let glossary = [term("Lead", "Anfrage", &[]), rule, scoped];
        let found = missing(
            "Churn of leads, anfrage per month by plan and order 2026 – Trial refunds winback q4",
            &glossary,
            &sources,
        );
        let words: Vec<(&str, u32)> = found.iter().map(|m| (m.word.as_str(), m.tables)).collect();
        // "leads" is not found by the search either; the guess offers it as an alias
        assert_eq!(
            words,
            [("Churn", 0), ("leads", 0), ("Trial", 2), ("refunds", 0), ("winback", 0)]
        );
        assert!(missing("churn of max@example.com", &glossary, &sources).is_empty());
    }

    #[test]
    fn list_follows_the_glossary() {
        let mut gaps = Gaps::default();
        record(&mut gaps, search("1", 1, &["churn", "KPIs"], &["shop.cancellations"]));
        record(&mut gaps, search("2", 2, &["Churn"], &[]));
        record(&mut gaps, search("3", 3, &["Mahnung"], &[]));
        assert!(read_table(&mut gaps, "2", "shop.subscriptions") && read_table(&mut gaps, "2", "Shop.Cancellations"));
        assert!(!read_table(&mut gaps, "2", "SHOP.subscriptions") && !read_table(&mut gaps, "x", "shop.a"));
        assert!(read_table(&mut gaps, "3", "finance.invoices"));

        let mut glossary = vec![
            term("Dashboard", "KPI board", &[]),
            term("Open invoice", "OP", &["finance.invoices"]),
        ];
        let list = words(&gaps, &glossary);
        let rows: Vec<(&str, usize, Option<&str>)> = list
            .iter()
            .map(|w| (w.word.as_str(), w.count, w.guess.as_deref()))
            .collect();
        assert_eq!(
            rows,
            [
                ("Churn", 2, None),
                ("Mahnung", 1, Some("Open invoice")),
                ("KPIs", 1, Some("Dashboard"))
            ]
        );
        assert_eq!(list[0].texts, ["Churn per month", "churn KPIs per month"]);
        assert_eq!(
            (list[0].tables[0].name.as_str(), list[0].tables[0].count),
            ("Shop.Cancellations", 2)
        );

        // two terms with that table: no guess
        glossary.push(term("Paid invoice", "", &["finance.invoices"]));
        assert_eq!(words(&gaps, &glossary)[1].guess, None);
        // an alias explains the word, ignoring hides it until it is shown again
        glossary[1].aliases = "OP, Mahnung".into();
        assert!(set_ignored(&mut gaps, "CHURN", true) && !set_ignored(&mut gaps, "churn", true));
        assert_eq!(words(&gaps, &glossary).len(), 1);
        assert!(set_ignored(&mut gaps, "churn", false));
        assert_eq!(words(&gaps, &glossary).len(), 2);
    }

    #[test]
    fn caps() {
        let mut gaps = Gaps::default();
        for i in 0..=MAX_SEARCHES {
            record(&mut gaps, search(&i.to_string(), 1, &["a"], &[]));
        }
        assert_eq!((gaps.searches.len(), gaps.searches[0].id.as_str()), (MAX_SEARCHES, "1"));
        let mut long = search("long", 1, &["a"], &[]);
        long.text = "ü".repeat(MAX_TEXT + 1);
        record(&mut gaps, long);
        assert_eq!(gaps.searches.last().unwrap().text.chars().count(), MAX_TEXT + 1);
        for i in 0..MAX_TABLES {
            assert!(read_table(&mut gaps, "long", &format!("s.t{i}")));
        }
        assert!(!read_table(&mut gaps, "long", "s.more"));
    }
}
