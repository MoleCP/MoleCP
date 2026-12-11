//! glossary.yaml: model, reader and writer (ADR 0016; scopes and bound tables ADR 0042) plus the pure parts of
//! `GlossaryStore` (validation, topics, import merge, catalog table index for the table picker).
//! File watching, drafts persistence and the panels are engine/UI work.

use std::collections::HashMap;
use std::fmt::Write as _;
use std::hash::BuildHasher;
use std::sync::atomic::{AtomicU64, Ordering};

use molecp_core::models::{CatalogError, is_valid_alias};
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

/// A connection (`reports1` – all its databases) or one database module of it (`reports1/mysql`) – the scope of a
/// term and the source a table is bound to (ADR 0042). Both parts are names like connection names: glossary files
/// come from chats, so anything else is refused (`parse`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SourceScope {
    pub connection: String,
    pub module: Option<String>,
}

impl SourceScope {
    /// `connection` or `connection/module`, surrounding blanks ignored.
    pub fn parse(text: &str) -> Result<Self, String> {
        let value = trim_blank(text);
        let (connection, module) = match value.split_once('/') {
            Some((c, m)) => (c, Some(m)),
            None => (value, None),
        };
        let valid = |name: &str| is_valid_alias(name);
        if !valid(connection) || module.is_some_and(|m| !valid(m)) {
            return Err(format!(
                "“{value}” is not a connection or connection/module name (letters, digits, . _ -)"
            ));
        }
        Ok(Self {
            connection: connection.to_owned(),
            module: module.map(str::to_owned),
        })
    }

    pub fn text(&self) -> String {
        match &self.module {
            Some(module) => format!("{}/{module}", self.connection),
            None => self.connection.clone(),
        }
    }

    /// Is `other` the same or a narrower scope (`reports1` covers `reports1/mysql`)?
    pub fn covers(&self, other: &SourceScope) -> bool {
        case_insensitive_eq(&self.connection, &other.connection)
            && self
                .module
                .as_deref()
                .is_none_or(|wanted| other.module.as_deref().is_some_and(|m| case_insensitive_eq(m, wanted)))
    }

    /// Same connection (server) as the source `id` – a table moved inside one server is looked up there first.
    pub fn same_connection(&self, id: &str) -> bool {
        let server = id.split_once('/').map_or(id, |(s, _)| s);
        case_insensitive_eq(server, &self.connection)
    }

    /// Does this scope cover the database source `id` (`<server>` or `<server>/<label>`, ADR 0031) whose module
    /// label is `module`? The first database's id is the bare server id, so `reports1/mysql` also matches the source
    /// `reports1` with the module `mysql`. Case-insensitive like MCP server names.
    pub fn matches(&self, id: &str, module: Option<&str>) -> bool {
        let (server, suffix) = match id.split_once('/') {
            Some((s, m)) => (s, Some(m)),
            None => (id, None),
        };
        if !case_insensitive_eq(server, &self.connection) {
            return false;
        }
        self.module.as_deref().is_none_or(|wanted| {
            suffix.is_some_and(|m| case_insensitive_eq(m, wanted))
                || module.is_some_and(|m| case_insensitive_eq(m, wanted))
        })
    }
}

/// One table reference of a term: `schema.table`, optionally bound to a database source (ADR 0042). Unbound, the
/// data catalog finds the servers that have it (ADR 0016); bound, that source is named first – and when it no longer
/// has the table (moved), the catalog lookup still finds it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct GlossaryTable {
    pub name: String,
    /// `connection` or `connection/module` as written (checked by `GlossaryEntry::problems` / `load`).
    pub source: Option<String>,
}

impl GlossaryTable {
    pub fn unbound(name: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            source: None,
        }
    }

    /// The bound source, if any and valid.
    pub fn bound(&self) -> Option<SourceScope> {
        let text = self.source.as_deref().map(trim_blank).filter(|s| !s.is_empty())?;
        SourceScope::parse(text).ok()
    }
}

/// One term of the glossary (glossary.yaml): what it means and in which tables the data lives.
/// Tables are named as `schema.table` – which server has them comes from the data catalog, so moving a table to
/// another server needs no glossary change; a table may be bound to one source (ADR 0042). A term may be scoped to
/// connections or database modules; without a scope it is global.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct GlossaryEntry {
    pub id: EntryId,
    pub topic: String,
    pub term: String,
    /// Comma separated in the editor and in the file
    pub aliases: String,
    pub description: String,
    /// `connection` / `connection/module` values (ADR 0042); empty = global.
    pub scopes: Vec<String>,
    pub tables: Vec<GlossaryTable>,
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

    /// Table names (trimmed, without empty ones).
    pub fn table_list(&self) -> Vec<String> {
        self.bound_tables().into_iter().map(|(name, _)| name).collect()
    }

    /// Table names with their bound source (`None` = any server).
    pub fn bound_tables(&self) -> Vec<(String, Option<SourceScope>)> {
        self.tables
            .iter()
            .map(|t| (trim_blank(&t.name).to_owned(), t.bound()))
            .filter(|(name, _)| !name.is_empty())
            .collect()
    }

    /// Valid scopes (trimmed, empty ones left out); empty = global term.
    pub fn scope_list(&self) -> Vec<SourceScope> {
        self.scopes
            .iter()
            .filter(|s| !trim_blank(s).is_empty())
            .filter_map(|s| SourceScope::parse(s).ok())
            .collect()
    }

    pub fn is_global(&self) -> bool {
        self.scopes.iter().all(|s| trim_blank(s).is_empty())
    }

    /// Does this term apply to one of the sources (`(id, module)`)? Global terms always do.
    pub fn applies_to<'a>(&self, sources: impl IntoIterator<Item = (&'a str, Option<&'a str>)>) -> bool {
        if self.is_global() {
            return true;
        }
        let scopes = self.scope_list();
        sources
            .into_iter()
            .any(|(id, module)| scopes.iter().any(|s| s.matches(id, module)))
    }

    /// "reports1, reports1/mysql" – for answers and the editor.
    pub fn scope_text(&self) -> String {
        self.scope_list()
            .iter()
            .map(SourceScope::text)
            .collect::<Vec<_>>()
            .join(", ")
    }

    /// Problems of the scope and bound-source values (shared by `problems` and `load`).
    fn name_problems(&self) -> Vec<String> {
        let scopes = self.scopes.iter().map(String::as_str);
        let sources = self.tables.iter().filter_map(|t| t.source.as_deref());
        scopes
            .chain(sources)
            .filter(|s| !trim_blank(s).is_empty())
            .filter_map(|s| SourceScope::parse(s).err())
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
            // PostgreSQL catalogs name tables database.schema.table (catalog.rs `qualified_name`).
            if !matches!(split_omitting_empty(&table, '.').len(), 2 | 3) {
                list.push(format!(
                    "Table “{table}” must be written as schema.table (PostgreSQL: database.schema.table)"
                ));
            }
        }
        if self.always && trim_ws_nl(&self.instructions).is_empty() {
            list.push("“Apply to every question” needs instructions".to_owned());
        }
        list.extend(self.name_problems());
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
    /// The whole file is for these connections / database modules (ADR 0044) – a glossary dedicated to one
    /// database. Empty = a global glossary (the file is a plain list of terms, as before).
    pub scopes: Vec<String>,
    pub entries: Vec<GlossaryEntry>,
}

impl GlossaryFile {
    /// The terms as the MCP tools use them: a term without an own scope gets the file's scope (ADR 0044).
    pub fn effective_entries(&self) -> Vec<GlossaryEntry> {
        let scopes = clean_scopes(&self.scopes);
        self.entries
            .iter()
            .map(|entry| {
                let mut entry = entry.clone();
                if entry.is_global() {
                    entry.scopes.clone_from(&scopes);
                }
                entry
            })
            .collect()
    }
}

fn clean_scopes(scopes: &[String]) -> Vec<String> {
    scopes
        .iter()
        .map(|s| trim_blank(s).to_owned())
        .filter(|s| !s.is_empty())
        .collect()
}

/// Problems of a file scope (invalid names) – refused on load, shown in the editor.
pub fn file_scope_problems(scopes: &[String]) -> Vec<String> {
    clean_scopes(scopes)
        .iter()
        .filter_map(|s| SourceScope::parse(s).err())
        .collect()
}

/// A term's own scope must lie inside the file's scope (a narrower database of it): a glossary dedicated to
/// `reports1` may hold a term only for `reports1/mysql`, never one for another connection (ADR 0044).
pub fn outside_file_scope(entry: &GlossaryEntry, file_scopes: &[String]) -> Vec<String> {
    let file: Vec<SourceScope> = clean_scopes(file_scopes)
        .iter()
        .filter_map(|s| SourceScope::parse(s).ok())
        .collect();
    if file.is_empty() {
        return Vec::new();
    }
    let names: Vec<String> = file.iter().map(SourceScope::text).collect();
    entry
        .scope_list()
        .iter()
        .filter(|own| !file.iter().any(|f| f.covers(own)))
        .map(|own| {
            format!(
                "“{}” is outside the glossary's scope ({})",
                own.text(),
                names.join(", ")
            )
        })
        .collect()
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
    // A glossary dedicated to a database: `scope:` + `terms:` (ADR 0044); otherwise a plain list of terms
    let (file_scopes, items): (Vec<String>, &[Value]) = if let Some(items) = value.as_list() {
        (Vec::new(), items)
    } else if let Some(terms) = value.get("terms") {
        let scopes = match value.get("scope") {
            Some(Value::List(list)) => list.iter().filter_map(Value::as_string).collect(),
            Some(Value::Scalar(s)) => vec![s.clone()],
            _ => Vec::new(),
        };
        let items = match terms {
            Value::List(list) => list.as_slice(),
            Value::Null => &[],
            _ => return Err(CatalogError("glossary.yaml: 'terms' must be a list of terms".into())),
        };
        (scopes, items)
    } else {
        return Err(CatalogError(
            "glossary.yaml must contain a list of terms (or 'scope' and 'terms')".into(),
        ));
    };
    if let Some(problem) = file_scope_problems(&file_scopes).first() {
        return Err(CatalogError(format!("Glossary scope: {problem}")));
    }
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
            Some(Value::List(list)) => list.iter().filter_map(table_of).collect(),
            Some(Value::Scalar(s)) => vec![GlossaryTable::unbound(s.clone())],
            _ => Vec::new(),
        };
        let scopes = match item.get("scope") {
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
        let entry = GlossaryEntry {
            id: EntryId::new(),
            topic: text_of(item.get("topic")),
            term: term.to_owned(),
            aliases,
            description: text_of(item.get("description")),
            scopes,
            tables,
            columns,
            example: text_of(item.get("example")),
            instructions: text_of(item.get("instructions")),
            always: item.get("always").and_then(Value::as_bool).unwrap_or(false),
        };
        // Scopes and bound sources are names – a shared file with anything else is refused (ADR 0042)
        let outside = outside_file_scope(&entry, &file_scopes);
        if let Some(problem) = entry.name_problems().first().or(outside.first()) {
            return Err(CatalogError(format!(
                "Glossary entry {} ({term}): {problem}",
                index + 1
            )));
        }
        entries.push(entry);
    }
    Ok(GlossaryFile {
        scopes: clean_scopes(&file_scopes),
        entries,
    })
}

/// A `tables` item: `schema.table` or `{table: schema.table, source: connection[/module]}`.
fn table_of(value: &Value) -> Option<GlossaryTable> {
    if let Some(name) = value.as_string() {
        return Some(GlossaryTable::unbound(name));
    }
    let name = value.get("table")?.as_string()?;
    let source = value
        .get("source")
        .and_then(Value::as_string)
        .filter(|s| !trim_blank(s).is_empty());
    Some(GlossaryTable { name, source })
}

fn text_of(value: Option<&Value>) -> String {
    trim_ws_nl(value.and_then(Value::as_str).unwrap_or_default()).to_owned()
}

/// The file as the Glossary tab saves it (byte-identical to `tests/golden/glossary.render.yaml`).
pub fn render(file: &GlossaryFile) -> String {
    let terms = render_terms(&file.entries);
    let scopes = clean_scopes(&file.scopes);
    if scopes.is_empty() {
        return format!("---\n{terms}");
    }
    // A dedicated glossary: the file scope first, the terms indented below `terms:` (ADR 0044)
    let mut out = String::from("---\n");
    match scopes.as_slice() {
        [one] => out += &field("scope", one, 0),
        several => {
            out += "scope:\n";
            for scope in several {
                let _ = writeln!(out, "  - {}", quote(scope));
            }
        }
    }
    out += "terms:\n";
    // blank lines inside literal blocks stay blank (the YAML reader keeps them in the block)
    for line in terms.lines() {
        if line.is_empty() {
            out.push('\n');
        } else {
            let _ = writeln!(out, "  {line}");
        }
    }
    out
}

fn render_terms(entries: &[GlossaryEntry]) -> String {
    let mut out = String::new();
    let mut last_topic: Option<String> = None;
    for entry in grouped(entries) {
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
        let scopes: Vec<&str> = entry
            .scopes
            .iter()
            .map(|s| trim_blank(s))
            .filter(|s| !s.is_empty())
            .collect();
        match scopes.as_slice() {
            [] => {}
            [one] => out += &field("  scope", one, 2),
            several => {
                out += "  scope:\n";
                for scope in several {
                    let _ = writeln!(out, "    - {}", quote(scope));
                }
            }
        }
        let tables: Vec<(&str, Option<&str>)> = entry
            .tables
            .iter()
            .map(|t| {
                (
                    trim_blank(&t.name),
                    t.source.as_deref().map(trim_blank).filter(|s| !s.is_empty()),
                )
            })
            .filter(|(name, _)| !name.is_empty())
            .collect();
        if !tables.is_empty() {
            out += "  tables:\n";
            for (name, source) in tables {
                match source {
                    None => {
                        let _ = writeln!(out, "    - {}", quote(name));
                    }
                    Some(source) => {
                        let _ = writeln!(out, "    - table: {}\n      source: {}", quote(name), quote(source));
                    }
                }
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
/// `file_scopes` = the file's own scope (ADR 0044): a term's scope must lie inside it.
pub fn draft_problems<'a>(
    drafts: &'a [GlossaryEntry],
    file_scopes: &[String],
) -> Vec<(&'a GlossaryEntry, Vec<String>)> {
    drafts
        .iter()
        .map(|d| {
            let mut list = d.problems(drafts);
            list.extend(outside_file_scope(d, file_scopes));
            (d, list)
        })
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

/// AI Assistants → Data Catalog → "Add to Glossary": a new term for this table.
pub fn entry_for_table(table: &str) -> GlossaryEntry {
    let term = split_omitting_empty(table, '.')
        .last()
        .map_or_else(|| table.to_owned(), |s| (*s).to_owned());
    GlossaryEntry {
        term,
        tables: vec![GlossaryTable::unbound(table)],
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

/// Catalog tables matching the picker's search text (all words, in any order; empty = all), at most 80.
pub fn picker_results<S: BuildHasher>(index: &HashMap<String, IndexedTable, S>, filter: &str) -> Vec<String> {
    let lowered = filter.to_lowercase();
    let words = split_omitting_empty(&lowered, ' ');
    let mut found: Vec<String> = index
        .iter()
        .filter(|(key, _)| words.iter().all(|w| key.contains(w)))
        .map(|(_, t)| t.name.clone())
        .collect();
    // Without a filter the whole catalog is listed alphabetically; with one the shortest names come first.
    found.sort_by(|a, b| {
        let by_length = if words.is_empty() {
            std::cmp::Ordering::Equal
        } else {
            char_count(a).cmp(&char_count(b))
        };
        by_length.then_with(|| a.cmp(b))
    });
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
        assert_eq!(entry.tables, vec![GlossaryTable::unbound("shop.orders")]);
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
            "glossary.yaml must contain a list of terms (or 'scope' and 'terms')"
        );
        assert_eq!(
            load("- topic: x\n").unwrap_err().0,
            "Glossary entry 1: 'term' is required"
        );
        let mut a = GlossaryEntry {
            term: "PRO".into(),
            // database.schema.table (PostgreSQL) is fine, four parts are not
            tables: vec![GlossaryTable::unbound("a.b.c"), GlossaryTable::unbound("a.b.c.d")],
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

    #[test]
    fn scopes_and_bound_tables_round_trip() {
        let text = "- term: Status\n  scope: reports1/mysql\n  tables:\n    - shop.orders\n    - table: shop.invoices\n      \
                    source: reports1\n- term: Archive\n  scope:\n    - archive\n    - reports1/pg\n";
        let file = load(text).unwrap();
        let status = &file.entries[0];
        assert_eq!(status.scopes, vec!["reports1/mysql"]);
        assert_eq!(status.tables[1].source.as_deref(), Some("reports1"));
        assert_eq!(status.table_list(), vec!["shop.orders", "shop.invoices"]);
        let rendered = render(&file);
        assert!(
            rendered.contains(
                "  scope: reports1/mysql\n  tables:\n    - shop.orders\n    - table: shop.invoices\n      source: reports1\n"
            ),
            "{rendered}"
        );
        assert!(
            rendered.contains("  scope:\n    - archive\n    - reports1/pg\n"),
            "{rendered}"
        );
        assert_eq!(render(&load(&rendered).unwrap()), rendered);
        assert!(!status.is_global() && GlossaryEntry::new().is_global());
        assert_eq!(file.entries[1].scope_text(), "archive, reports1/pg");
    }

    #[test]
    fn dedicated_glossary_file() {
        // ADR 0044: `scope` + `terms` – the file's scope goes to every term without an own one
        let text = "scope: reports1\nterms:\n  - term: Status 3\n    example: |\n      SELECT 1\n\n      SELECT 2\n  \
                    - term: Replica\n    scope: reports1/mysql\n";
        let file = load(text).unwrap();
        assert_eq!(file.scopes, vec!["reports1"]);
        assert!(file.entries[0].is_global());
        let effective = file.effective_entries();
        assert_eq!(effective[0].scopes, vec!["reports1"]);
        assert_eq!(effective[1].scopes, vec!["reports1/mysql"]);
        let rendered = render(&file);
        assert!(
            rendered.starts_with("---\nscope: reports1\nterms:\n  # general\n  - term: Status 3\n"),
            "{rendered}"
        );
        // blank lines inside a literal block stay blank
        assert!(rendered.contains("      SELECT 1\n\n      SELECT 2\n"), "{rendered}");
        assert_eq!(render(&load(&rendered).unwrap()), rendered);
        assert_eq!(load(&rendered).unwrap().entries[0].example, "SELECT 1\n\nSELECT 2");
        // several scopes as a list; no scope renders the plain list as before
        let several = GlossaryFile {
            scopes: vec!["a".into(), "b/pg".into()],
            entries: Vec::new(),
        };
        assert_eq!(render(&several), "---\nscope:\n  - a\n  - b/pg\nterms:\n");
        assert!(load(&render(&several)).unwrap().entries.is_empty());
        assert!(render(&GlossaryFile::default()) == "---\n");
        // a term outside the file's scope, an invalid file scope, terms that are no list: refused
        assert!(load("scope: reports1\nterms:\n  - term: X\n    scope: archive\n").is_err());
        assert!(load("scope: \"-x\"\nterms:\n  - term: X\n").is_err());
        assert!(load("scope: a\nterms: x\n").is_err());
        assert!(load("scope: a\n").is_err());
        // covers / outside_file_scope
        let wide = SourceScope::parse("reports1").unwrap();
        let narrow = SourceScope::parse("Reports1/mysql").unwrap();
        assert!(wide.covers(&narrow) && !narrow.covers(&wide) && narrow.covers(&narrow));
        let entry = GlossaryEntry {
            term: "X".into(),
            scopes: vec!["archive".into()],
            ..GlossaryEntry::new()
        };
        assert_eq!(outside_file_scope(&entry, &[]).len(), 0);
        assert_eq!(
            outside_file_scope(&entry, &["reports1".into()]),
            vec!["“archive” is outside the glossary's scope (reports1)"]
        );
        assert_eq!(
            draft_problems(std::slice::from_ref(&entry), &["reports1".into()]).len(),
            1
        );
        assert!(wide.same_connection("reports1/archive") && !wide.same_connection("reports10"));
    }

    #[test]
    fn scope_matching() {
        let module = SourceScope::parse(" reports1/mysql ").unwrap();
        let connection = SourceScope::parse("Reports1").unwrap();
        // the first database's id is the bare server id
        assert!(module.matches("reports1", Some("mysql")));
        assert!(module.matches("reports1/MySQL", None));
        assert!(!module.matches("reports1/pg", Some("pg")));
        assert!(!module.matches("reports1", None));
        assert!(connection.matches("reports1/pg", Some("pg")) && connection.matches("reports1", None));
        assert!(!connection.matches("reports10", None));
        let scoped = GlossaryEntry {
            scopes: vec!["reports1/pg".into()],
            ..Default::default()
        };
        assert!(scoped.applies_to([("reports1/pg", Some("pg"))]));
        assert!(!scoped.applies_to([("reports1", Some("mysql"))]));
        assert!(GlossaryEntry::new().applies_to(std::iter::empty()));
    }

    #[test]
    fn invalid_scopes_are_refused() {
        for bad in ["-x", "a/b/c", "a b", "a/", "/b", "x\ny", "a;rm"] {
            assert!(SourceScope::parse(bad).is_err(), "{bad:?}");
        }
        let error = load("- term: A\n  scope: \"a b\"\n").unwrap_err().0;
        assert!(
            error.starts_with("Glossary entry 1 (A): “a b” is not a connection"),
            "{error}"
        );
        assert!(load("- term: A\n  tables:\n    - table: s.t\n      source: -o\n").is_err());
        let entry = GlossaryEntry {
            term: "A".into(),
            scopes: vec!["ok".into(), "not ok".into()],
            tables: vec![GlossaryTable {
                name: "s.t".into(),
                source: Some("x/y/z".into()),
            }],
            ..Default::default()
        };
        assert_eq!(entry.problems(&[]).len(), 2);
    }
}
