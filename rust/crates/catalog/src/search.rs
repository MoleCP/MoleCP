//! MCP tools `find_data` and `describe_table` (ADR 0016): search the glossary and the
//! per-user data catalogs so Claude finds the right server without opening tunnels to look around.
//! Servers with `ai: named` ("explicit only") are left out of the search; servers without database access never appear.
//! Only servers selected for Connect (or with an active tunnel) are passed in – see `mcp::in_connect` (ADR 0025).
//! Loading the glossary and catalog files is the caller's part (`GlossaryLoad`, the `load` closure of `sources`).
//! Scoped terms and team rules count only for their connections/databases, bound tables name their source first
//! (ADR 0042).

use std::collections::{BTreeSet, HashMap, HashSet};
use std::fmt::Write as _;

use molecp_core::models::DatabaseEngine;
use molecp_core::text::trim_blank;
use serde_json::Value;

use crate::catalog::{CatalogColumn, CatalogTable, ServerSchema, Timestamp};
use crate::glossary::{GlossaryEntry, GlossaryFile, SourceScope};
use crate::text::{case_insensitive_eq, char_count, characters, split_omitting_empty};

/// Text of a tool answer and whether it is an error (`isError` of the MCP result).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Answer {
    pub text: String,
    pub is_error: bool,
}

impl Answer {
    pub fn ok(text: impl Into<String>) -> Self {
        Self {
            text: text.into(),
            is_error: false,
        }
    }

    pub fn error(text: impl Into<String>) -> Self {
        Self {
            text: text.into(),
            is_error: true,
        }
    }
}

/// One server from the app's server list (control socket) with its catalog.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Source {
    pub id: String,
    pub status: String,
    pub explicit: bool,
    pub catalog: Option<ServerSchema>,
    /// "`MySQL`" / "`PostgreSQL`"
    pub engine: String,
    /// Module label of the database (`mysql`) – glossary scopes may name it (ADR 0042).
    pub module: Option<String>,
}

impl Source {
    pub fn usable(&self) -> bool {
        self.catalog.as_ref().is_some_and(|c| c.access)
    }

    /// `(id, module)` as glossary scopes match it.
    pub fn key(&self) -> Key<'_> {
        (self.id.as_str(), self.module.as_deref())
    }

    pub fn label(&self) -> String {
        if self.engine == DatabaseEngine::Postgresql.title() {
            format!("{} ({}, PostgreSQL)", self.id, self.status)
        } else {
            format!("{} ({})", self.id, self.status)
        }
    }
}

/// A database source as glossary scopes see it: id and module label (`SourceScope::matches`).
pub type Key<'a> = (&'a str, Option<&'a str>);

fn keys<'a>(sources: &[&'a Source]) -> Vec<Key<'a>> {
    sources.iter().map(|s| s.key()).collect()
}

/// Key of a control socket server item (`module`; older apps only sent `forward` for further databases).
fn value_key(server: &Value) -> Key<'_> {
    (
        json_str(server, "id").unwrap_or_default(),
        json_str(server, "module").or_else(|| json_str(server, "forward")),
    )
}

/// String field of a control socket value.
pub(crate) fn json_str<'a>(object: &'a Value, key: &str) -> Option<&'a str> {
    object.get(key).and_then(Value::as_str)
}

/// Boolean field of a control socket value: `true`/`false`, also the numbers 0 and 1.
pub(crate) fn json_bool(object: &Value, key: &str) -> Option<bool> {
    match object.get(key)? {
        Value::Bool(b) => Some(*b),
        Value::Number(n) => match n.as_f64() {
            Some(v) if v.abs() < f64::EPSILON => Some(false),
            Some(v) if (v - 1.0).abs() < f64::EPSILON => Some(true),
            _ => None,
        },
        _ => None,
    }
}

/// Sources of the servers of the control socket's list; `load` reads a server's catalog file (`DataCatalog.load`).
pub fn sources(servers: &[Value], load: &dyn Fn(&str) -> Option<ServerSchema>) -> Vec<Source> {
    servers
        .iter()
        .map(|server| {
            let id = json_str(server, "id").unwrap_or_default().to_owned();
            Source {
                status: json_str(server, "status").unwrap_or_default().to_owned(),
                explicit: json_bool(server, "explicit").unwrap_or(false),
                catalog: load(&id),
                engine: json_str(server, "engine").unwrap_or("MySQL").to_owned(),
                module: value_key(server).1.map(str::to_owned),
                id,
            }
        })
        .collect()
}

/// The glossary the app uses, as loaded by the caller: entries plus the read error ("glossary.yaml: …").
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct GlossaryLoad {
    pub entries: Vec<GlossaryEntry>,
    pub error: Option<String>,
}

impl GlossaryLoad {
    /// `file_name` = last path component of the glossary file (shown in front of the error).
    pub fn from_result<E: std::fmt::Display>(file_name: &str, result: Result<GlossaryFile, E>) -> Self {
        match result {
            Ok(file) => Self {
                entries: file.entries,
                error: None,
            },
            Err(e) => Self {
                entries: Vec::new(),
                error: Some(format!("{file_name}: {e}")),
            },
        }
    }
}

/// `yyyy-MM-dd HH:mm` of a time at the given UTC offset (seconds) – shown in local time, so the caller passes the
/// local offset of that date.
pub fn minute_text(time: Timestamp, utc_offset: i64) -> String {
    let iso = Timestamp(time.0 + utc_offset).iso8601();
    format!("{} {}", &iso[..10], &iso[11..16])
}

/// Glossary terms marked "apply to every question": put in front of every tool answer (and the MCP
/// instructions), so Claude follows them even when it never searches the glossary. All of them – scoped rules with
/// an `[only for …]` prefix (`list_servers`, MCP instructions: the text must not depend on the selection).
pub fn rules_lines(glossary: &[GlossaryEntry]) -> Vec<String> {
    rules_of(glossary, None)
}

/// Rules that apply when these sources are involved: global ones plus the scoped ones matching a source (ADR 0042).
pub fn rules_lines_for(glossary: &[GlossaryEntry], sources: &[Key<'_>]) -> Vec<String> {
    rules_of(glossary, Some(sources))
}

fn rules_of(glossary: &[GlossaryEntry], sources: Option<&[Key<'_>]>) -> Vec<String> {
    let rules: Vec<&GlossaryEntry> = glossary
        .iter()
        .filter(|e| e.always && !e.instructions.is_empty())
        .filter(|e| sources.is_none_or(|keys| e.applies_to(keys.iter().copied())))
        .collect();
    if rules.is_empty() {
        return Vec::new();
    }
    let mut lines = vec!["TEAM RULES (from the glossary – always follow them):".to_owned()];
    lines.extend(rules.iter().map(|e| {
        let only = if e.is_global() {
            String::new()
        } else {
            format!("[only for {}] ", e.scope_text())
        };
        format!("- {only}{}: {}", e.term, e.instructions.replace('\n', "\n  "))
    }));
    lines.push(String::new());
    lines
}

fn joined(lines: &[String]) -> String {
    if lines.is_empty() {
        String::new()
    } else {
        lines.join("\n") + "\n"
    }
}

/// Rules of the glossary the app uses, as text in front of a tool answer ("" without rules).
pub fn rules_text(glossary: &[GlossaryEntry]) -> String {
    joined(&rules_lines(glossary))
}

/// Rules for a `query` on this server (control socket item): global ones plus those scoped to it.
pub fn rules_text_for_server(glossary: &[GlossaryEntry], server: &Value) -> String {
    joined(&rules_lines_for(glossary, &[value_key(server)]))
}

/// Short catalog state for `list_servers`.
pub fn catalog_text(source: &Source, date_text: &dyn Fn(Timestamp) -> String) -> String {
    match &source.catalog {
        None => "none".to_owned(),
        Some(c) if !c.access => "no database access".to_owned(),
        Some(c) => format!("{}, {} tables", date_text(c.updated), c.tables.len()),
    }
}

/// Filler words of questions – English plus the most common German ones (users ask their assistant in either).
const STOP_WORDS: [&str; 44] = [
    "the", "and", "for", "with", "per", "of", "in", "by", "on", "to", "from", "all", "every", "show", "list", "how",
    "is", "are", "what", "which", "where", "me", "it", "an", "at", "as", "or", "was", "were", "this", "that", "many",
    "der", "die", "das", "und", "pro", "für", "mit", "den", "ein", "eine", "wie", "viele",
];

/// Lowercased search words (letters, digits, `_`), at least 2 characters, no stop words, no duplicates.
pub fn tokens(query: &str) -> Vec<String> {
    let lowered = query.to_lowercase();
    let mut seen: Vec<String> = Vec::new();
    let mut word = String::new();
    let flush = |word: &mut String, seen: &mut Vec<String>| {
        if char_count(word) >= 2 && !STOP_WORDS.contains(&word.as_str()) && !seen.contains(word) {
            seen.push(word.clone());
        }
        word.clear();
    };
    for character in characters(&lowered) {
        // a character counts as letter / number by its first scalar
        let first = character.chars().next().unwrap_or(' ');
        if first.is_alphabetic() || first.is_numeric() || character == "_" {
            word.push_str(character);
        } else {
            flush(&mut word, &mut seen);
        }
    }
    flush(&mut word, &mut seen);
    seen
}

// MARK: find_data

/// `find_data`: glossary terms first, then the catalog tables ranked with IDF-like weights.
/// `all` = the Connect servers with their catalogs (`sources`).
pub fn find(query: &str, glossary: &GlossaryLoad, all: &[Source]) -> Answer {
    let asked = tokens(query);
    if asked.is_empty() {
        return Answer::error("Give some keywords, e.g. “newsletter signups per month”.");
    }
    let searched: Vec<&Source> = all.iter().filter(|s| !s.explicit && s.usable()).collect();
    // Scoped terms count when one of their sources is in the search – also before its catalog exists (ADR 0042)
    let in_search: Vec<&Source> = all.iter().filter(|s| !s.explicit).collect();
    let in_search = keys(&in_search);

    // Glossary terms first: they name the right tables for business terms
    let mut scored: Vec<(&GlossaryEntry, i64)> = glossary
        .entries
        .iter()
        .filter(|e| e.applies_to(in_search.iter().copied()))
        .map(|e| (e, score_entry(e, &asked)))
        .filter(|(_, p)| *p > 0)
        .collect();
    scored.sort_by(|a, b| b.1.cmp(&a.1));
    scored.truncate(8);
    let terms: Vec<&GlossaryEntry> = scored.iter().map(|(e, _)| *e).collect();
    let glossary_tables: HashSet<String> = terms
        .iter()
        .flat_map(|e| e.table_list().into_iter().map(|t| t.to_lowercase()))
        .collect();
    // Bound tables name their source first (ADR 0042), tables of a scoped term its scope (ADR 0044)
    let mut bound: HashMap<String, Vec<SourceScope>> = HashMap::new();
    for entry in &terms {
        for (table, scopes) in lookup_scopes(entry) {
            bound.entry(table.to_lowercase()).or_default().extend(scopes);
        }
    }
    // A term found by its name or alias also searches for its codes (term and short aliases): "VIP customers"
    // → GOLD → "gold" (when schemas or tables carry such codes, the glossary needs no table lists).
    // Longer aliases are words ("Upgrade") – rare in the catalog, they would outweigh the question.
    let mut words = asked.clone();
    for (entry, points) in &scored {
        if *points < 5 {
            continue;
        }
        for name in std::iter::once(entry.term.clone()).chain(entry.alias_list()) {
            if name.contains(' ') {
                continue;
            }
            for token in tokens(&name) {
                if (3..=5).contains(&char_count(&token)) && !words.contains(&token) {
                    words.push(token);
                }
            }
        }
    }
    let expanded: Vec<&String> = words.iter().filter(|w| !asked.contains(w)).collect();

    // Pass 1: which keyword matches which table how well
    let mut matches: Vec<(&Source, TableMatch)> = Vec::new();
    let mut table_count = 0usize;
    let mut frequency = vec![0usize; words.len()];
    for source in &searched {
        for table in source.catalog.as_ref().map_or(&[][..], |c| c.tables.as_slice()) {
            table_count += 1;
            let found = TableMatch::new(table, &words);
            for (index, hit) in found.hits.iter().enumerate() {
                if *hit > 0.0 {
                    frequency[index] += 1;
                }
            }
            if found.hits.iter().any(|h| *h > 0.0) {
                matches.push((source, found));
            }
        }
    }
    // Pass 2: rare keywords ("pageviews") weigh more than common ones ("gold" is in a thousand tables)
    #[allow(clippy::cast_precision_loss)]
    let weights: Vec<f64> = frequency
        .iter()
        .map(|f| (table_count.max(1) as f64 / (*f).max(1) as f64).log2() + 1.0)
        .collect();

    let mut order: Vec<String> = Vec::new();
    let mut hits: HashMap<String, Hit> = HashMap::new();
    for (source, found) in matches {
        let key = found.table.qualified_name().to_lowercase();
        let points = found.score(&weights) + if glossary_tables.contains(&key) { 50.0 } else { 0.0 };
        if let Some(hit) = hits.get_mut(&key) {
            hit.servers.push(source);
            if points > hit.score {
                hit.score = points;
                hit.table = found.table;
                hit.columns = found.columns;
            }
        } else {
            order.push(key.clone());
            hits.insert(
                key,
                Hit {
                    table: found.table,
                    score: points,
                    servers: vec![source],
                    columns: found.columns,
                },
            );
        }
    }
    let mut ranked: Vec<&Hit> = order.iter().filter_map(|k| hits.get(k)).collect();
    ranked.sort_by(|a, b| {
        b.score
            .total_cmp(&a.score)
            .then_with(|| b.table.rows.unwrap_or(0).cmp(&a.table.rows.unwrap_or(0)))
    });

    let mut out = rules_lines_for(&glossary.entries, &in_search);
    if let Some(error) = &glossary.error {
        out.push(format!("Glossary could not be read – {error}"));
    }
    if !terms.is_empty() {
        out.push("GLOSSARY (maintained by the team – trust it over table names):".to_owned());
        for entry in &terms {
            out.extend(glossary_lines(entry, &searched));
        }
        out.push(String::new());
    }
    if !expanded.is_empty() {
        let list: Vec<&str> = expanded.iter().map(|s| s.as_str()).collect();
        out.push(format!("Also searched for (from the glossary): {}", list.join(", ")));
    }
    if ranked.is_empty() {
        out.push("No matching tables in the data catalog.".to_owned());
    } else {
        out.push("TABLES (best matches first, from the user's data catalog):".to_owned());
        for hit in ranked.iter().take(15) {
            out.push(table_line(hit.table));
            let key = hit.table.qualified_name().to_lowercase();
            let scopes = bound.get(&key).map_or(&[][..], Vec::as_slice);
            out.push(format!(
                "  servers: {}",
                labels(&bound_first(&ordered(&hit.servers), scopes))
            ));
            if !hit.columns.is_empty() {
                let columns: Vec<String> = hit
                    .columns
                    .iter()
                    .take(8)
                    .map(|c| format!("{} ({})", c.name, c.kind))
                    .collect();
                out.push(format!("  matching columns: {}", columns.join(", ")));
            }
        }
        if ranked.len() > 15 {
            out.push(format!("… {} more – use more specific keywords", ranked.len() - 15));
        }
    }
    out.push(String::new());
    out.extend(coverage_lines(all));
    out.push("Prefer a server that is already connected. describe_table shows all columns of a table.".to_owned());
    Answer::ok(out.join("\n"))
}

/// One ranked table of `find` (best match over all servers that have it).
struct Hit<'a> {
    table: &'a CatalogTable,
    score: f64,
    servers: Vec<&'a Source>,
    columns: Vec<&'a CatalogColumn>,
}

fn contains(text: Option<&str>, word: &str) -> bool {
    text.is_some_and(|t| t.to_lowercase().contains(word))
}

fn score_entry(entry: &GlossaryEntry, words: &[String]) -> i64 {
    let aliases = entry.alias_list();
    let tables = entry.table_list();
    let mut points = 0;
    for word in words {
        if entry.term.to_lowercase() == *word || aliases.iter().any(|a| a.to_lowercase() == *word) {
            points += 8;
        } else if contains(Some(&entry.term), word) || aliases.iter().any(|a| contains(Some(a), word)) {
            points += 5;
        } else if tables.iter().any(|t| contains(Some(t), word)) {
            points += 3;
        } else if contains(Some(&entry.description), word)
            || contains(Some(&entry.topic), word)
            || contains(Some(&entry.instructions), word)
        {
            points += 2;
        } else if entry
            .columns
            .iter()
            .any(|c| contains(Some(&c.name), word) || contains(Some(&c.description), word))
        {
            points += 1;
        }
    }
    points
}

/// How well one table matches each keyword: name counts most, then schema, comment and column names.
struct TableMatch<'a> {
    table: &'a CatalogTable,
    hits: Vec<f64>,
    columns: Vec<&'a CatalogColumn>,
}

impl<'a> TableMatch<'a> {
    fn new(table: &'a CatalogTable, words: &[String]) -> Self {
        let mut found = Self {
            table,
            hits: Vec::with_capacity(words.len()),
            columns: Vec::new(),
        };
        let name = table.name.to_lowercase();
        for word in words {
            let mut hit: f64 = 0.0;
            if name == *word {
                hit = 6.0;
            } else if name.contains(word.as_str()) {
                hit = 4.0;
            }
            if contains(Some(&table.schema), word) {
                hit = hit.max(3.0);
            }
            if contains(table.note(), word) {
                hit = hit.max(2.0);
            }
            // Columns only for keywords the table name does not explain ("PageViews_*" columns are noise)
            if char_count(word) >= 3 && hit == 0.0 {
                let matching: Vec<&CatalogColumn> = table
                    .columns
                    .iter()
                    .filter(|c| contains(Some(&c.name), word) || contains(c.comment.as_deref(), word))
                    .collect();
                if !matching.is_empty() {
                    hit = 1.0;
                    for column in matching {
                        if !found.columns.iter().any(|c| c.name == column.name) {
                            found.columns.push(column);
                        }
                    }
                }
            }
            found.hits.push(hit);
        }
        found
    }

    /// Every matched keyword adds a bonus (tables matching several keywords win); copies and backups lose a little.
    fn score(&self, weights: &[f64]) -> f64 {
        let mut points: f64 = self
            .hits
            .iter()
            .zip(weights)
            .map(|(hit, weight)| if *hit > 0.0 { (hit + 2.0) * weight } else { 0.0 })
            .sum();
        let name = self.table.name.to_lowercase();
        if is_copy_name(&name) || self.table.schema.to_lowercase().contains("spielwiese") {
            points *= 0.8;
        }
        points
    }
}

/// `(backup|_old|_bak|_copy|tmp|test|_\d{4}[-_]\d{2})` on the lowercased table name (digits: ASCII).
fn is_copy_name(name: &str) -> bool {
    if ["backup", "_old", "_bak", "_copy", "tmp", "test"]
        .iter()
        .any(|p| name.contains(p))
    {
        return true;
    }
    let chars: Vec<char> = name.chars().collect();
    chars.windows(8).any(|w| {
        w[0] == '_'
            && w[1..5].iter().all(char::is_ascii_digit)
            && (w[5] == '-' || w[5] == '_')
            && w[6..8].iter().all(char::is_ascii_digit)
    })
}

fn glossary_lines(entry: &GlossaryEntry, sources: &[&Source]) -> Vec<String> {
    let aliases = entry.alias_list();
    let mut first = format!("- {}", entry.term);
    if !entry.topic.is_empty() {
        let _ = write!(first, " [{}]", entry.topic);
    }
    if !aliases.is_empty() {
        let _ = write!(first, " (also: {})", aliases.join(", "));
    }
    if !entry.is_global() {
        let _ = write!(first, " (only for {})", entry.scope_text());
    }
    let mut lines = vec![first];
    if !entry.description.is_empty() {
        lines.push(format!("  {}", entry.description.replace('\n', "\n  ")));
    }
    if !entry.instructions.is_empty() && !entry.always {
        lines.push(format!(
            "  INSTRUCTIONS (follow them): {}",
            entry.instructions.replace('\n', "\n  ")
        ));
    }
    for (table, scope) in entry.bound_tables() {
        let having: Vec<&Source> = sources.iter().copied().filter(|s| has(s, &table)).collect();
        let having = ordered(&having);
        let missing = "not in your data catalog (no access, or server never connected)";
        let Some(scope) = scope else {
            // a term of a dedicated glossary names its own databases first (ADR 0044)
            let having = bound_first(&having, &entry.scope_list());
            let found = if having.is_empty() {
                missing.to_owned()
            } else {
                format!("on {}", labels(&having))
            };
            lines.push(format!("  table {table}: {found}"));
            continue;
        };
        let on_bound: Vec<&Source> = having.iter().copied().filter(|s| matches(&scope, s)).collect();
        let found = if !on_bound.is_empty() {
            format!("on {}", labels(&on_bound))
        } else if having.is_empty() {
            missing.to_owned()
        } else {
            // the binding never hides a table: it was moved, renamed or the bound catalog is missing. Tables mostly
            // move inside one server – another database of the bound connection is named first (ADR 0044).
            let (same, elsewhere): (Vec<&Source>, Vec<&Source>) =
                having.iter().partition(|s| scope.same_connection(&s.id));
            if same.is_empty() {
                format!(
                    "not in the catalog of its bound source (moved?) – found on {}",
                    labels(&having)
                )
            } else if elsewhere.is_empty() {
                format!(
                    "not in the catalog of its bound source (moved within the server?) – found on {}",
                    labels(&same)
                )
            } else {
                format!(
                    "not in the catalog of its bound source (moved within the server?) – found on {}, also on {}",
                    labels(&same),
                    labels(&elsewhere)
                )
            }
        };
        lines.push(format!("  table {table} (bound to {}): {found}", scope.text()));
    }
    for column in &entry.columns {
        let note = if column.description.is_empty() {
            String::new()
        } else {
            format!(": {}", column.description)
        };
        lines.push(format!("  column {}{note}", column.name));
    }
    if !entry.example.is_empty() {
        lines.push(format!("  example:\n    {}", entry.example.replace('\n', "\n    ")));
    }
    lines
}

fn table_line(table: &CatalogTable) -> String {
    let mut line = table.qualified_name() + if table.is_view() { " (view)" } else { "" };
    let mut details: Vec<String> = Vec::new();
    if let Some(rows) = table.rows
        && !table.is_view()
    {
        details.push(format!("≈{rows} rows"));
    }
    details.push(format!("{} columns", table.columns.len()));
    let _ = write!(line, "  {}", details.join(", "));
    if let Some(comment) = table.note() {
        let _ = write!(line, " – {comment}");
    }
    line
}

/// What the search could not see – so Claude asks instead of guessing.
fn coverage_lines(all: &[Source]) -> Vec<String> {
    let mut lines = Vec::new();
    let missing: Vec<&str> = all
        .iter()
        .filter(|s| s.catalog.is_none() && !s.explicit)
        .map(|s| s.id.as_str())
        .collect();
    if !missing.is_empty() {
        lines.push(format!(
            "No data catalog yet (never connected since the catalog exists – tables unknown): {}",
            missing.join(", ")
        ));
    }
    let denied: Vec<&str> = all
        .iter()
        .filter(|s| s.catalog.as_ref().is_some_and(|c| !c.access))
        .map(|s| s.id.as_str())
        .collect();
    if !denied.is_empty() {
        lines.push(format!("No database access for this user: {}", denied.join(", ")));
    }
    let explicit: Vec<&str> = all.iter().filter(|s| s.explicit).map(|s| s.id.as_str()).collect();
    if !explicit.is_empty() {
        lines.push(format!(
            "Not searched – use only when the user names them explicitly: {}",
            explicit.join(", ")
        ));
    }
    lines
}

fn has(source: &Source, qualified: &str) -> bool {
    source.catalog.as_ref().is_some_and(|c| {
        c.tables
            .iter()
            .any(|t| case_insensitive_eq(&t.qualified_name(), qualified))
    })
}

fn matches(scope: &SourceScope, source: &Source) -> bool {
    let (id, module) = source.key();
    scope.matches(id, module)
}

/// Sources a glossary binding names first, then other databases of the same connection (tables mostly move inside
/// one server – ADR 0044), the rest in their order.
fn bound_first<'a>(sources: &[&'a Source], scopes: &[SourceScope]) -> Vec<&'a Source> {
    let rank = |s: &&Source| {
        if scopes.iter().any(|scope| matches(scope, s)) {
            0
        } else if scopes.iter().any(|scope| scope.same_connection(&s.id)) {
            1
        } else {
            2
        }
    };
    let mut out = sources.to_vec();
    // stable: the order inside a rank stays (connected first)
    out.sort_by_key(rank);
    out
}

/// Where each table of a term is looked up first: its bound source, else the term's scope (ADR 0042/0044).
fn lookup_scopes(entry: &GlossaryEntry) -> Vec<(String, Vec<SourceScope>)> {
    let own = entry.scope_list();
    entry
        .bound_tables()
        .into_iter()
        .map(|(table, bound)| (table, bound.map_or_else(|| own.clone(), |b| vec![b])))
        .filter(|(_, scopes)| !scopes.is_empty())
        .collect()
}

/// Connected servers first.
fn ordered<'a>(sources: &[&'a Source]) -> Vec<&'a Source> {
    let connected = sources.iter().copied().filter(|s| s.status == "connected");
    connected
        .chain(sources.iter().copied().filter(|s| s.status != "connected"))
        .collect()
}

fn labels(sources: &[&Source]) -> String {
    sources.iter().map(|s| s.label()).collect::<Vec<_>>().join(", ")
}

// MARK: describe_table

/// `server` is a resolved server id (any server, also `ai: named` ones when named) or `None` (search all others).
pub fn describe(
    name: &str,
    server: Option<&str>,
    glossary: &[GlossaryEntry],
    all: &[Source],
    date_text: &dyn Fn(Timestamp) -> String,
) -> Answer {
    let wanted = trim_blank(name).replace('`', "");
    // PostgreSQL catalogs name tables database.schema.table (the schema field is "database.schema") – a two-part
    // check refused every PostgreSQL table (seen 2026-11-29: webstats.tracking.sessions)
    if !(2..=3).contains(&split_omitting_empty(&wanted, '.').len()) {
        return Answer::error("Give the table as schema.table (PostgreSQL: database.schema.table).");
    }
    let candidates: Vec<&Source> = all
        .iter()
        .filter(|s| s.usable() && server.map_or(!s.explicit, |id| s.id == id))
        .collect();
    let having_unordered: Vec<&Source> = candidates.iter().copied().filter(|s| has(s, &wanted)).collect();
    // Terms naming the table: global ones and those scoped to a source that has it (ADR 0042) – or to another
    // database of the same server (the table moved inside it, ADR 0044)
    let having_keys = keys(&having_unordered);
    let terms: Vec<&GlossaryEntry> = glossary
        .iter()
        .filter(|e| e.table_list().iter().any(|t| case_insensitive_eq(t, &wanted)))
        .filter(|e| {
            e.applies_to(having_keys.iter().copied())
                || e.scope_list()
                    .iter()
                    .any(|scope| having_unordered.iter().any(|s| scope.same_connection(&s.id)))
        })
        .collect();
    let scopes: Vec<SourceScope> = terms
        .iter()
        .flat_map(|e| lookup_scopes(e))
        .filter(|(t, _)| case_insensitive_eq(t, &wanted))
        .flat_map(|(_, scopes)| scopes)
        .collect();
    let having = bound_first(&ordered(&having_unordered), &scopes);
    let found = having.first().and_then(|first| {
        let table = first
            .catalog
            .as_ref()?
            .tables
            .iter()
            .find(|t| case_insensitive_eq(&t.qualified_name(), &wanted))?;
        Some((*first, table))
    });
    let Some((first, table)) = found else {
        let table_name = split_omitting_empty(&wanted, '.')
            .last()
            .map(|s| s.to_lowercase())
            .unwrap_or_default();
        let similar: BTreeSet<String> = candidates
            .iter()
            .flat_map(|s| s.catalog.as_ref().map_or(&[][..], |c| c.tables.as_slice()))
            .filter(|t| t.name.to_lowercase() == table_name)
            .map(CatalogTable::qualified_name)
            .collect();
        let mut text = format!(
            "{wanted} is not in the data catalog{}.",
            server.map(|s| format!(" of {s}")).unwrap_or_default()
        );
        if !similar.is_empty() {
            let _ = write!(
                text,
                " Same table name in: {}.",
                similar.into_iter().collect::<Vec<_>>().join(", ")
            );
        }
        let _ = write!(
            text,
            " If the server was changed recently, run DESCRIBE {wanted} with query."
        );
        return Answer::error(text);
    };

    let mut column_notes: HashMap<String, String> = HashMap::new();
    for column in terms.iter().flat_map(|e| &e.columns) {
        if column.description.is_empty() {
            continue;
        }
        // "device" or "PageViews.device" / "schema.table.device"
        let key = split_omitting_empty(&column.name, '.')
            .last()
            .map(|s| s.to_lowercase())
            .unwrap_or_default();
        column_notes.insert(key, column.description.clone());
    }

    let mut out = rules_lines_for(glossary, &having_keys);
    out.push(table_line(table));
    out.push(format!("servers: {}", labels(&having)));
    if let Some(catalog) = &first.catalog {
        out.push(format!(
            "columns from the catalog of {}, {}",
            first.id,
            date_text(catalog.updated)
        ));
    }
    for entry in &terms {
        let description = if entry.description.is_empty() {
            String::new()
        } else {
            format!(" – {}", entry.description)
        };
        out.push(format!("glossary: {}{description}", entry.term));
        if !entry.instructions.is_empty() && !entry.always {
            out.push(format!("  INSTRUCTIONS (follow them): {}", entry.instructions));
        }
    }
    out.push(String::new());
    out.push("column\ttype\tdescription".to_owned());
    for column in &table.columns {
        let note: Vec<&str> = [
            column.comment.as_deref(),
            column_notes.get(&column.name.to_lowercase()).map(String::as_str),
        ]
        .into_iter()
        .flatten()
        .collect();
        out.push(format!("{}\t{}\t{}", column.name, column.kind, note.join(" – ")));
    }
    Answer::ok(out.join("\n"))
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use crate::catalog::CatalogColumn;

    fn table(schema: &str, name: &str, rows: i64, columns: &[&str]) -> CatalogTable {
        CatalogTable {
            schema: schema.into(),
            name: name.into(),
            comment: None,
            rows: Some(rows),
            view: None,
            columns: columns
                .iter()
                .map(|c| CatalogColumn {
                    name: (*c).into(),
                    kind: "int".into(),
                    comment: None,
                })
                .collect(),
        }
    }

    fn source(id: &str, status: &str, tables: Vec<CatalogTable>) -> Source {
        Source {
            id: id.into(),
            status: status.into(),
            explicit: false,
            catalog: Some(ServerSchema {
                server: id.into(),
                updated: Timestamp(0),
                access: true,
                error: None,
                tables,
                engine: None,
            }),
            engine: "MySQL".into(),
            module: None,
        }
    }

    #[test]
    fn tokens_and_minutes() {
        assert_eq!(
            tokens("Show the GOLD signups per device, für a_b x"),
            vec!["gold", "signups", "device", "a_b"]
        );
        assert_eq!(minute_text(Timestamp(1_793_700_725), 3600), "2026-11-03 11:12");
    }

    #[test]
    fn find_ranks_rare_words_and_glossary() {
        let mut gold_tables: Vec<CatalogTable> = (0..20).map(|i| table("gold", &format!("t{i}"), 1, &["id"])).collect();
        gold_tables.push(table("gold", "PageViews", 5, &["device", "conversion"]));
        gold_tables.push(table("gold", "PageViews_backup", 9, &["device"]));
        let all = vec![
            source("a", "disconnected", gold_tables),
            source("b", "connected", vec![table("gold", "pageviews", 1, &["x"])]),
            Source {
                id: "none".into(),
                status: String::new(),
                explicit: false,
                catalog: None,
                engine: "MySQL".into(),
                module: None,
            },
        ];
        let glossary = GlossaryLoad {
            entries: vec![GlossaryEntry {
                term: "GOLD".into(),
                aliases: "VIP".into(),
                ..Default::default()
            }],
            error: None,
        };
        let answer = find("vip pageviews device", &glossary, &all);
        assert!(!answer.is_error);
        let text = answer.text;
        assert!(text.contains("GLOSSARY (maintained by the team"), "{text}");
        assert!(text.contains("Also searched for (from the glossary): gold"), "{text}");
        let first = text.lines().position(|l| l.starts_with("gold.PageViews ")).unwrap();
        let backup = text
            .lines()
            .position(|l| l.starts_with("gold.PageViews_backup"))
            .unwrap();
        assert!(first < backup, "{text}");
        assert!(text.contains("  servers: b (connected), a (disconnected)"), "{text}");
        assert!(text.contains("No data catalog yet (never connected since the catalog exists – tables unknown): none"));
        assert!(find("a ,", &glossary, &all).is_error);
    }

    #[test]
    fn describe_postgres_table_by_its_three_part_name() {
        let all = vec![source(
            "pg",
            "connected",
            vec![table("webstats.tracking", "sessions", 3000, &["id"])],
        )];
        let fmt = |_: Timestamp| "D".to_owned();
        let answer = describe("webstats.tracking.sessions", None, &[], &all, &fmt);
        assert!(!answer.is_error, "{}", answer.text);
        assert!(answer.text.contains("webstats.tracking.sessions"), "{}", answer.text);
        assert!(describe("a.b.c.d", None, &[], &all, &fmt).is_error);
    }

    #[test]
    fn describe_table_with_notes() {
        let mut t = table("shop", "orders", 3, &["id", "state"]);
        t.columns[0].comment = Some("key".into());
        let all = vec![
            source("s", "connected", vec![t]),
            source("x", "connected", vec![table("crm", "orders", 1, &[])]),
        ];
        let glossary = vec![GlossaryEntry {
            term: "Orders".into(),
            tables: vec![crate::glossary::GlossaryTable::unbound("Shop.Orders")],
            columns: vec![crate::glossary::GlossaryColumn {
                name: "orders.state".into(),
                description: "1 = open".into(),
            }],
            ..Default::default()
        }];
        let fmt = |_: Timestamp| "D".to_owned();
        let answer = describe(" `shop`.`orders` ", None, &glossary, &all, &fmt);
        assert_eq!(
            answer.text,
            "shop.orders  ≈3 rows, 2 columns\nservers: s (connected)\ncolumns from the catalog of s, D\n\
             glossary: Orders\n\ncolumn\ttype\tdescription\nid\tint\tkey\nstate\tint\t1 = open"
        );
        let missing = describe("other.orders", None, &glossary, &all, &fmt);
        assert!(missing.is_error);
        assert_eq!(
            missing.text,
            "other.orders is not in the data catalog. Same table name in: crm.orders, shop.orders. \
             If the server was changed recently, run DESCRIBE other.orders with query."
        );
        assert!(describe("orders", None, &glossary, &all, &fmt).is_error);
    }

    #[test]
    fn scoped_terms_rules_and_bound_tables() {
        use crate::glossary::GlossaryTable;
        let mut live = source("live", "disconnected", vec![table("shop", "orders", 5, &["status"])]);
        live.module = Some("mysql".into());
        let archive = source("archive", "connected", vec![table("shop", "orders", 9, &["status"])]);
        let all = vec![live, archive];
        let entries = vec![
            GlossaryEntry {
                term: "Order status".into(),
                scopes: vec!["live/mysql".into()],
                tables: vec![GlossaryTable {
                    name: "shop.orders".into(),
                    source: Some("live".into()),
                }],
                instructions: "status 3 = paid".into(),
                always: true,
                ..Default::default()
            },
            GlossaryEntry {
                term: "Legacy status".into(),
                scopes: vec!["gone".into()],
                instructions: "never shown".into(),
                always: true,
                ..Default::default()
            },
        ];
        let glossary = GlossaryLoad {
            entries: entries.clone(),
            error: None,
        };
        let text = find("order status", &glossary, &all).text;
        assert!(
            text.contains("- [only for live/mysql] Order status: status 3 = paid"),
            "{text}"
        );
        assert!(!text.contains("Legacy"), "{text}");
        assert!(text.contains("- Order status (only for live/mysql)"), "{text}");
        assert!(
            text.contains("  table shop.orders (bound to live): on live (disconnected)"),
            "{text}"
        );
        // the bound source comes first although the other one is connected
        assert!(
            text.contains("  servers: live (disconnected), archive (connected)"),
            "{text}"
        );
        // without the scoped source the term and its rule are gone
        let only_archive = vec![all[1].clone()];
        let text = find("order status", &glossary, &only_archive).text;
        assert!(!text.contains("Order status"), "{text}");
        // moved: the binding never hides the table
        let mut emptied = source("live", "connected", vec![]);
        emptied.module = Some("mysql".into());
        let moved = vec![emptied, all[1].clone()];
        let text = find("order status", &glossary, &moved).text;
        assert!(
            text.contains("(bound to live): not in the catalog of its bound source (moved?) – found on archive"),
            "{text}"
        );
        // list_servers / instructions: every rule, scoped ones marked
        let rules = rules_text(&entries);
        assert!(rules.contains("[only for gone] Legacy status") && rules.contains("[only for live/mysql]"));
        let query = rules_text_for_server(&entries, &serde_json::json!({"id": "archive"}));
        assert!(query.is_empty(), "{query}");
        let query = rules_text_for_server(&entries, &serde_json::json!({"id": "live", "module": "mysql"}));
        assert!(query.contains("status 3 = paid"), "{query}");
        // describe_table: columns from the bound source, scoped rule only where it applies
        let fmt = |_: Timestamp| "D".to_owned();
        let answer = describe("shop.orders", None, &entries, &all, &fmt);
        assert!(
            answer
                .text
                .contains("servers: live (disconnected), archive (connected)"),
            "{}",
            answer.text
        );
        assert!(
            answer.text.contains("columns from the catalog of live"),
            "{}",
            answer.text
        );
        let answer = describe("shop.orders", Some("archive"), &entries, &all, &fmt);
        assert!(!answer.text.contains("status 3"), "{}", answer.text);
    }

    #[test]
    fn dedicated_glossary_and_tables_moved_inside_a_server() {
        use crate::glossary::{GlossaryFile, GlossaryTable};
        // ADR 0044: a glossary for reports1/mysql; the table moved to another database of the same server
        let mut mysql = source("reports1", "connected", vec![]);
        mysql.module = Some("mysql".into());
        let mut second = source(
            "reports1/archive",
            "disconnected",
            vec![table("shop", "orders", 5, &["status"])],
        );
        second.module = Some("archive".into());
        let other = source("live", "connected", vec![table("shop", "orders", 9, &["status"])]);
        let all = vec![other, mysql, second];
        let file = GlossaryFile {
            scopes: vec!["reports1/mysql".into()],
            entries: vec![
                GlossaryEntry {
                    term: "Order status".into(),
                    tables: vec![GlossaryTable {
                        name: "shop.orders".into(),
                        source: Some("reports1/mysql".into()),
                    }],
                    ..Default::default()
                },
                GlossaryEntry {
                    term: "Order count".into(),
                    tables: vec![GlossaryTable::unbound("shop.orders")],
                    ..Default::default()
                },
            ],
        };
        let glossary = GlossaryLoad {
            entries: file.effective_entries(),
            error: None,
        };
        let text = find("order status", &glossary, &all).text;
        assert!(text.contains("- Order status (only for reports1/mysql)"), "{text}");
        assert!(
            text.contains(
                "(bound to reports1/mysql): not in the catalog of its bound source (moved within the server?) – found on \
                 reports1/archive (disconnected), also on live (connected)"
            ),
            "{text}"
        );
        // the same server comes first, also before a connected other server
        assert!(
            text.contains("  servers: reports1/archive (disconnected), live (connected)"),
            "{text}"
        );
        // a term of the dedicated glossary without binding: its own server first
        let text = find("order count", &glossary, &all).text;
        assert!(
            text.contains("  table shop.orders: on reports1/archive (disconnected), live (connected)"),
            "{text}"
        );
        // the glossary does not count where its database is not searched
        let text = find("order status", &glossary, &all[..1]).text;
        assert!(!text.contains("Order status"), "{text}");
        let fmt = |_: Timestamp| "D".to_owned();
        let answer = describe("shop.orders", None, &glossary.entries, &all, &fmt);
        assert!(
            answer.text.contains("columns from the catalog of reports1/archive"),
            "{}",
            answer.text
        );
    }
}
