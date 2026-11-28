//! glossary.yaml: model, reader and writer (ADR 0016) plus the pure parts of
//! `GlossaryStore` (validation, topics, import merge, catalog table index for the table picker).
//! File watching, drafts persistence and the panels are engine/UI work.

use std::collections::HashMap;
use std::fmt::Write as _;
use std::hash::BuildHasher;
use std::sync::atomic::{AtomicU64, Ordering};

use molecp_core::models::CatalogError;
use molecp_core::text::{split_newlines, trim_blank};
use molecp_core::yaml::quote;
use molecp_core::yaml::{self, Value};

use crate::catalog::ServerSchema;
use crate::text::{case_insensitive_eq, char_count, is_icu_space, split_omitting_empty, trim_ws_nl};

/// Identity of an entry while editing – not written to the file.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct EntryId(u64);

impl EntryId {
    /// A new id, unique within this process.
    pub fn new() -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(1);
        Self(NEXT.fetch_add(1, Ordering::Relaxed))
    }
}

impl Default for EntryId {
    fn default() -> Self {
        Self::new()
    }
}

/// One column note of a term.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct GlossaryColumn {
    pub name: String,
    pub description: String,
}

/// One term of the glossary (glossary.yaml): what it means and in which tables the data lives.
/// Tables are named as `schema.table` only – which server has them comes from the data catalog, so moving a
/// table to another server needs no glossary change.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct GlossaryEntry {
    pub id: EntryId,
    pub topic: String,
    pub term: String,
    /// Comma separated in the editor and in the file
    pub aliases: String,
    pub description: String,
    pub tables: Vec<String>,
    pub columns: Vec<GlossaryColumn>,
    pub example: String,
    /// Instructions for AI assistants, like a prompt ("always use LIMIT 100") – given whenever the term comes up,
    /// or with `always` in every answer of the MCP server (team rules).
    pub instructions: String,
    pub always: bool,
}

impl GlossaryEntry {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn title(&self) -> &str {
        if trim_blank(&self.term).is_empty() {
            "(unnamed)"
        } else {
            &self.term
        }
    }

    pub fn alias_list(&self) -> Vec<String> {
        self.aliases
            .split(',')
            .map(|a| trim_blank(a).to_owned())
            .filter(|a| !a.is_empty())
            .collect()
    }

    pub fn table_list(&self) -> Vec<String> {
        self.tables
            .iter()
            .map(|t| trim_blank(t).to_owned())
            .filter(|t| !t.is_empty())
            .collect()
    }

    /// Problems that prevent saving (empty = fine).
    pub fn problems(&self, all_entries: &[GlossaryEntry]) -> Vec<String> {
        let mut list = Vec::new();
        let name = trim_blank(&self.term);
        if name.is_empty() {
            list.push("Term is required".to_owned());
        }
        if !name.is_empty()
            && all_entries
                .iter()
                .any(|e| e.id != self.id && case_insensitive_eq(trim_blank(&e.term), name))
        {
            list.push(format!("Term “{name}” is used twice"));
        }
        for table in self.table_list() {
            if split_omitting_empty(&table, '.').len() != 2 {
                list.push(format!("Table “{table}” must be written as schema.table"));
            }
        }
        if self.always && trim_ws_nl(&self.instructions).is_empty() {
            list.push("“Apply to every question” needs instructions".to_owned());
        }
        list
    }

    /// Same content, other identity.
    #[must_use]
    pub fn copy(&self) -> Self {
        Self {
            id: EntryId::new(),
            term: format!("{} copy", self.term),
            ..self.clone()
        }
    }

    /// The content of `other` under this entry's identity (import replaces a term with the same name).
    #[must_use]
    pub fn filled(&self, other: &GlossaryEntry) -> Self {
        Self {
            id: self.id,
            ..other.clone()
        }
    }
}

/// The terms of one glossary.yaml, in file order.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct GlossaryFile {
    pub entries: Vec<GlossaryEntry>,
}

/// Settings key of the chosen glossary file (e.g. in a shared git repo); without it the app's own copy
/// `Application Support/MoleCP/glossary.yaml` is used.
pub const PATH_KEY: &str = "glossaryPath";

/// Reads glossary.yaml text (same YAML subset as connections.yaml, plus `|` blocks for SQL examples).
/// An empty document is an empty glossary. (A missing file is also an empty glossary – the caller's part.)
pub fn load(text: &str) -> Result<GlossaryFile, CatalogError> {
    let value = yaml::parse(text)?;
    if value == Value::Null {
        return Ok(GlossaryFile::default());
    }
    let Some(items) = value.as_list() else {
        return Err(CatalogError("glossary.yaml must contain a list of terms".into()));
    };
    let mut entries = Vec::with_capacity(items.len());
    for (index, item) in items.iter().enumerate() {
        let term = item.get("term").and_then(Value::as_str).unwrap_or_default();
        if term.is_empty() {
            return Err(CatalogError(format!(
                "Glossary entry {}: 'term' is required",
                index + 1
            )));
        }
        let aliases = match item.get("aliases").and_then(Value::as_list) {
            // comma separated text or a list
            Some(list) => list.iter().filter_map(Value::as_str).collect::<Vec<_>>().join(", "),
            None => text_of(item.get("aliases")),
        };
        let tables = match item.get("tables") {
            Some(Value::List(list)) => list.iter().filter_map(Value::as_string).collect(),
            Some(Value::Scalar(s)) => vec![s.clone()],
            _ => Vec::new(),
        };
        let columns = item
            .get("columns")
            .and_then(Value::as_list)
            .unwrap_or(&[])
            .iter()
            .filter_map(|c| {
                let name = c.get("name")?.as_string()?;
                Some(GlossaryColumn {
                    name,
                    description: text_of(c.get("description")),
                })
            })
            .collect();
        entries.push(GlossaryEntry {
            id: EntryId::new(),
            topic: text_of(item.get("topic")),
            term: term.to_owned(),
            aliases,
            description: text_of(item.get("description")),
            tables,
            columns,
            example: text_of(item.get("example")),
            instructions: text_of(item.get("instructions")),
            always: item.get("always").and_then(Value::as_bool).unwrap_or(false),
        });
    }
    Ok(GlossaryFile { entries })
}

fn text_of(value: Option<&Value>) -> String {
    trim_ws_nl(value.and_then(Value::as_str).unwrap_or_default()).to_owned()
}

/// The file as the Glossary tab saves it (byte-identical to `tests/golden/glossary.render.yaml`).
pub fn render(file: &GlossaryFile) -> String {
    let mut out = String::from("---\n");
    let mut last_topic: Option<String> = None;
    for entry in grouped(&file.entries) {
        let topic = trim_blank(&entry.topic);
        if last_topic.as_deref() != Some(topic) {
            let _ = writeln!(out, "# {}", if topic.is_empty() { "general" } else { topic });
            last_topic = Some(topic.to_owned());
        }
        out += &field("- term", trim_blank(&entry.term), 2);
        if !topic.is_empty() {
            out += &field("  topic", topic, 2);
        }
        let aliases = entry.alias_list();
        if !aliases.is_empty() {
            out += &field("  aliases", &aliases.join(", "), 2);
        }
        if !entry.description.is_empty() {
            out += &field("  description", &entry.description, 2);
        }
        if !entry.instructions.is_empty() {
            out += &field("  instructions", &entry.instructions, 2);
        }
        if entry.always {
            out += "  always: yes\n";
        }
        let tables = entry.table_list();
        if !tables.is_empty() {
            out += "  tables:\n";
            for table in tables {
                let _ = writeln!(out, "    - {}", quote(&table));
            }
        }
        let columns: Vec<&GlossaryColumn> = entry
            .columns
            .iter()
            .filter(|c| !trim_blank(&c.name).is_empty())
            .collect();
        if !columns.is_empty() {
            out += "  columns:\n";
            for column in columns {
                out += &field("    - name", trim_blank(&column.name), 6);
                if !column.description.is_empty() {
                    out += &field("      description", &column.description, 6);
                }
            }
        }
        // SQL always as a block: keeps quotes, "#" and "--" exactly as written
        if !entry.example.is_empty() {
            out += &block("  example", &entry.example, 2);
        }
    }
    out
}

/// Entries of the same topic together, topics in order of appearance.
pub fn grouped(entries: &[GlossaryEntry]) -> Vec<&GlossaryEntry> {
    let mut order: Vec<&str> = Vec::new();
    for entry in entries {
        let topic = trim_blank(&entry.topic);
        if !order.contains(&topic) {
            order.push(topic);
        }
    }
    order
        .iter()
        .flat_map(|topic| entries.iter().filter(move |e| trim_blank(&e.topic) == *topic))
        .collect()
}

/// One line (quoted if needed); multi-line text or text with double quotes (`quote` would turn them into
/// single quotes) as a `|` block.
fn field(key: &str, value: &str, indent: usize) -> String {
    let trimmed = trim_ws_nl(value);
    if trimmed.contains('\n') || (trimmed.contains('"') && quote(trimmed) != trimmed) {
        return block(key, trimmed, indent);
    }
    format!("{key}: {}\n", quote(trimmed))
}

fn block(key: &str, value: &str, indent: usize) -> String {
    let padding = " ".repeat(indent + 2);
    let lines: Vec<String> = split_newlines(trim_ws_nl(value))
        .into_iter()
        .map(|line| {
            let content = line.trim_end_matches(is_icu_space);
            if content.is_empty() {
                String::new()
            } else {
                format!("{padding}{content}")
            }
        })
        .collect();
    format!("{key}: |\n{}\n", lines.join("\n"))
}

// MARK: Editing (pure parts of GlossaryStore)

/// Drafts with problems that prevent saving (Save is disabled while any exist).
pub fn draft_problems(drafts: &[GlossaryEntry]) -> Vec<(&GlossaryEntry, Vec<String>)> {
    drafts
        .iter()
        .map(|d| (d, d.problems(drafts)))
        .filter(|(_, p)| !p.is_empty())
        .collect()
}

/// Topics in order of appearance (topic picker).
pub fn topics(drafts: &[GlossaryEntry]) -> Vec<String> {
    let mut seen: Vec<String> = Vec::new();
    for draft in drafts {
        if !draft.topic.is_empty() && !seen.contains(&draft.topic) {
            seen.push(draft.topic.clone());
        }
    }
    seen
}

/// New term with the topic of the selected one (button "+").
pub fn new_entry(selected_topic: Option<&str>) -> GlossaryEntry {
    GlossaryEntry {
        topic: selected_topic.unwrap_or_default().to_owned(),
        ..GlossaryEntry::new()
    }
}

/// MCP tab → Data Catalog → "Add to Glossary": a new term for this table.
pub fn entry_for_table(table: &str) -> GlossaryEntry {
    let term = split_omitting_empty(table, '.')
        .last()
        .map_or_else(|| table.to_owned(), |s| (*s).to_owned());
    GlossaryEntry {
        term,
        tables: vec![table.to_owned()],
        ..GlossaryEntry::new()
    }
}

/// Terms that name this table.
pub fn terms_for_table<'a>(drafts: &'a [GlossaryEntry], table: &str) -> Vec<&'a GlossaryEntry> {
    drafts
        .iter()
        .filter(|d| d.table_list().iter().any(|t| case_insensitive_eq(t, table)))
        .collect()
}

/// Removes the selected draft; returns the id to select next (the following entry, else the last one).
pub fn delete_selected(drafts: &mut Vec<GlossaryEntry>, selected: EntryId) -> Option<EntryId> {
    let index = drafts.iter().position(|d| d.id == selected)?;
    drafts.remove(index);
    drafts.get(index).or(drafts.last()).map(|d| d.id)
}

/// Merges a received glossary.yaml into the drafts (same term = replaced, keeping the draft's identity);
/// the caller saves right away when the glossary was empty and nothing has problems (first import).
pub fn merge_import(drafts: &mut Vec<GlossaryEntry>, imported: Vec<GlossaryEntry>) {
    for entry in imported {
        if let Some(i) = drafts.iter().position(|d| case_insensitive_eq(&d.term, &entry.term)) {
            drafts[i] = drafts[i].filled(&entry);
        } else {
            drafts.push(entry);
        }
    }
}

/// One table of all catalogs (table picker, servers per table, column menu).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IndexedTable {
    pub name: String,
    pub servers: Vec<String>,
    pub columns: Vec<String>,
}

/// All tables of all catalogs with access, key = lowercased `schema.table`.
pub fn catalog_index(catalogs: &[ServerSchema]) -> HashMap<String, IndexedTable> {
    let mut index: HashMap<String, IndexedTable> = HashMap::new();
    for catalog in catalogs.iter().filter(|c| c.access) {
        for table in &catalog.tables {
            let qualified = table.qualified_name();
            let entry = index.entry(qualified.to_lowercase()).or_insert_with(|| IndexedTable {
                name: qualified,
                servers: Vec::new(),
                columns: table.columns.iter().map(|c| c.name.clone()).collect(),
            });
            entry.servers.push(catalog.server.clone());
        }
    }
    index
}

/// Catalog tables matching the picker's search text (all words, in any order), shortest names first, at most 80.
pub fn picker_results<S: BuildHasher>(index: &HashMap<String, IndexedTable, S>, filter: &str) -> Vec<String> {
    let lowered = filter.to_lowercase();
    let words = split_omitting_empty(&lowered, ' ');
    if words.is_empty() {
        return Vec::new();
    }
    let mut found: Vec<String> = index
        .iter()
        .filter(|(key, _)| words.iter().all(|w| key.contains(w)))
        .map(|(_, t)| t.name.clone())
        .collect();
    found.sort_by(|a, b| char_count(a).cmp(&char_count(b)).then_with(|| a.cmp(b)));
    found.truncate(80);
    found
}

pub fn indexed<'a, S: BuildHasher>(
    index: &'a HashMap<String, IndexedTable, S>,
    table: &str,
) -> Option<&'a IndexedTable> {
    index.get(&trim_blank(table).to_lowercase())
}

/// Column names of the given tables (menu "Add Column Note").
pub fn columns_of<S: BuildHasher>(index: &HashMap<String, IndexedTable, S>, tables: &[String]) -> Vec<String> {
    let mut names: Vec<String> = Vec::new();
    for table in tables {
        for column in indexed(index, table).map_or(&[][..], |t| t.columns.as_slice()) {
            if !names.contains(column) {
                names.push(column.clone());
            }
        }
    }
    names
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn golden_render() {
        let fixture = include_str!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../../tests/fixtures/glossary.yaml"
        ));
        let golden = include_str!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../../tests/golden/glossary.render.yaml"
        ));
        let first = render(&load(fixture).unwrap());
        assert_eq!(first, golden);
        assert_eq!(render(&load(&first).unwrap()), first, "render must be stable");
    }

    #[test]
    fn blocks_lists_and_columns_round_trip() {
        let text = "- term: Orders\n  aliases:\n    - ord\n    - bestellung\n  tables: shop.orders\n  \
                    description: \"say \\\"hi\\\"\"\n  columns:\n    - name: state\n      description: |\n        \
                    1 = open\n        2 = done   \n  example: |\n    SELECT 1 -- x\n    # y\n- term: Other\n";
        let file = load(text).unwrap();
        let entry = &file.entries[0];
        assert_eq!(entry.aliases, "ord, bestellung");
        assert_eq!(entry.tables, vec!["shop.orders"]);
        assert_eq!(entry.columns[0].description, "1 = open\n2 = done");
        let rendered = render(&file);
        assert!(rendered.contains("# general\n- term: Orders\n  aliases: ord, bestellung\n"));
        assert!(
            rendered
                .contains("  columns:\n    - name: state\n      description: |\n        1 = open\n        2 = done\n")
        );
        assert!(rendered.contains("  example: |\n    SELECT 1 -- x\n    # y\n"));
        assert_eq!(render(&load(&rendered).unwrap()), rendered);
    }

    #[test]
    fn errors_and_problems() {
        assert!(load("").unwrap().entries.is_empty());
        assert_eq!(
            load("a: 1\n").unwrap_err().0,
            "glossary.yaml must contain a list of terms"
        );
        assert_eq!(
            load("- topic: x\n").unwrap_err().0,
            "Glossary entry 1: 'term' is required"
        );
        let mut a = GlossaryEntry {
            term: "PRO".into(),
            tables: vec!["a.b.c".into()],
            always: true,
            ..Default::default()
        };
        let b = GlossaryEntry {
            term: " pro ".into(),
            ..Default::default()
        };
        a.instructions = " \n".into();
        let problems = a.problems(&[a.clone(), b]);
        assert_eq!(problems.len(), 3, "{problems:?}");
        assert_eq!(entry_for_table("shop.orders").term, "orders");
    }

    #[test]
    fn delete_and_merge() {
        let mut drafts = vec![
            GlossaryEntry {
                term: "A".into(),
                ..Default::default()
            },
            GlossaryEntry::new(),
        ];
        let (first, second) = (drafts[0].id, drafts[1].id);
        assert_eq!(delete_selected(&mut drafts, first), Some(second));
        let id = drafts[0].id;
        drafts[0].term = "x".into();
        merge_import(
            &mut drafts,
            vec![GlossaryEntry {
                term: "X".into(),
                description: "d".into(),
                ..Default::default()
            }],
        );
        assert_eq!(
            (drafts.len(), drafts[0].id, drafts[0].description.as_str()),
            (1, id, "d")
        );
    }
}
