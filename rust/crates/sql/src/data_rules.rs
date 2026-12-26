//! Data rules for AI assistants (ADR 0083): which tables and columns a statement of an assistant may not touch.
//! SECURITY-CRITICAL – one implementation for every tool that sends SQL for an assistant (`15-coding.md`).
//!
//! The check only accepts or refuses, it never changes a statement, and it refuses whatever it cannot follow. It works
//! on the tokens of our own lexer (no SQL parser, ADR 0083): a table with excluded columns must stand at a place where
//! a table can stand and be followed by something known; after that its excluded names, `*` and – `PostgreSQL` – the
//! whole row (`SELECT c`, `row_to_json(c)`, `c.to_jsonb`) are refused. Values are never masked: a filter on masked
//! values gave a wrong count without an error (prototype 2026-12-26).
//!
//! It prevents accidental access. A database user without these rights is the hard limit.

use std::collections::{BTreeMap, BTreeSet};

use molecp_core::data_rule::DataRule;
use molecp_core::models::DatabaseEngine;

use crate::lexer::{self, TokenKind};
use crate::read_only;
use crate::structure_state::Names;
use crate::tabular::TabularResult;
use crate::text::{substring, utf16};

// MARK: the live structure

/// A table, view or materialized view of the database.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct DbTable {
    pub schema: String,
    pub name: String,
    /// Name and type, in table order.
    pub columns: Vec<(String, String)>,
    /// A view's SELECT; empty = the login may not read it.
    pub view: Option<String>,
    /// `PostgreSQL`: the tables it inherits from (partitions) – their rules apply to it as well.
    pub parents: Vec<(String, String)>,
}

/// What the check needs to know about a database, read right before a statement.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct DbStructure {
    pub tables: Vec<DbTable>,
    /// Functions that are not built in: they may read any table.
    pub functions: BTreeSet<String>,
}

/// Extensions whose functions only work on their arguments – all others may read tables by name.
const HARMLESS_EXTENSIONS: &str = "'postgis', 'postgis_topology', 'postgis_raster', 'pg_trgm', 'pgcrypto', 'uuid-ossp', \
    'hstore', 'citext', 'unaccent', 'fuzzystrmatch', 'vector', 'ltree', 'intarray', 'cube', 'earthdistance', 'isn', \
    'btree_gin', 'btree_gist', 'h3', 'seg'";

/// Rows of (kind, a, b, c, d) – one statement, so one client run: `c` schema, table, column, type · `v` schema, view,
/// definition · `i` schema, table, parent schema, parent table · `f` –, function.
pub fn structure_query(engine: DatabaseEngine) -> Option<String> {
    match engine {
        DatabaseEngine::Mysql | DatabaseEngine::Mariadb => {
            let own = "NOT IN ('mysql', 'information_schema', 'performance_schema', 'sys')";
            Some(format!(
                "SELECT 'c' AS k, TABLE_SCHEMA AS a, TABLE_NAME AS b, COLUMN_NAME AS c, COLUMN_TYPE AS d, \
                 ORDINAL_POSITION AS n FROM information_schema.COLUMNS WHERE TABLE_SCHEMA {own} \
                 UNION ALL SELECT 'v', TABLE_SCHEMA, TABLE_NAME, VIEW_DEFINITION, '', 0 FROM information_schema.VIEWS \
                 WHERE TABLE_SCHEMA {own} \
                 UNION ALL SELECT 'f', '', ROUTINE_NAME, '', '', 0 FROM information_schema.ROUTINES \
                 WHERE ROUTINE_TYPE = 'FUNCTION' AND ROUTINE_SCHEMA {own} ORDER BY 1, 2, 3, 6"
            ))
        }
        DatabaseEngine::Postgresql => {
            let own = "n.nspname NOT IN ('pg_catalog', 'information_schema') AND n.nspname NOT LIKE 'pg\\_toast%' \
                       AND n.nspname NOT LIKE 'pg\\_temp%'";
            Some(format!(
                "SELECT 'c' AS k, n.nspname::text AS a, c.relname::text AS b, a.attname::text AS c, \
                 format_type(a.atttypid, a.atttypmod)::text AS d, a.attnum::int AS n FROM pg_class c \
                 JOIN pg_namespace n ON n.oid = c.relnamespace \
                 JOIN pg_attribute a ON a.attrelid = c.oid AND a.attnum > 0 AND NOT a.attisdropped \
                 WHERE c.relkind IN ('r', 'v', 'm', 'p', 'f') AND {own} \
                 UNION ALL SELECT 'v', n.nspname::text, c.relname::text, pg_get_viewdef(c.oid), '', 0 FROM pg_class c \
                 JOIN pg_namespace n ON n.oid = c.relnamespace WHERE c.relkind IN ('v', 'm') AND {own} \
                 UNION ALL SELECT 'i', n.nspname::text, c.relname::text, pn.nspname::text, p.relname::text, 0 \
                 FROM pg_inherits i JOIN pg_class c ON c.oid = i.inhrelid JOIN pg_namespace n ON n.oid = c.relnamespace \
                 JOIN pg_class p ON p.oid = i.inhparent JOIN pg_namespace pn ON pn.oid = p.relnamespace \
                 WHERE c.relkind IN ('r', 'p', 'f') \
                 UNION ALL SELECT 'f', '', f.proname::text, '', '', 0 FROM pg_proc f \
                 JOIN pg_namespace n ON n.oid = f.pronamespace WHERE {own} AND NOT EXISTS (SELECT 1 FROM pg_depend d \
                 JOIN pg_extension e ON e.oid = d.refobjid WHERE d.classid = 'pg_proc'::regclass AND d.objid = f.oid \
                 AND d.deptype = 'e' AND e.extname IN ({HARMLESS_EXTENSIONS})) ORDER BY 1, 2, 3, 6"
            ))
        }
        _ => None,
    }
}

impl DbStructure {
    /// `Err` for a row this does not know – an incomplete structure must never pass as the whole one.
    pub fn parse(result: &TabularResult) -> Result<Self, String> {
        let mut tables: BTreeMap<(String, String), DbTable> = BTreeMap::new();
        let mut functions = BTreeSet::new();
        for row in &result.rows {
            let text = |i: usize| row.get(i).cloned().flatten().unwrap_or_default();
            let (kind, a, b) = (text(0), text(1), text(2));
            if b.is_empty() {
                return Err("the structure of the database could not be read".into());
            }
            let table = |tables: &mut BTreeMap<(String, String), DbTable>, change: &dyn Fn(&mut DbTable)| {
                change(tables.entry((a.clone(), b.clone())).or_insert_with(|| DbTable {
                    schema: a.clone(),
                    name: b.clone(),
                    ..DbTable::default()
                }));
            };
            match kind.as_str() {
                "c" => table(&mut tables, &|t| t.columns.push((text(3), text(4)))),
                "v" => table(&mut tables, &|t| t.view = Some(text(3))),
                "i" => table(&mut tables, &|t| t.parents.push((text(3), text(4)))),
                "f" => {
                    functions.insert(b.to_lowercase());
                }
                _ => return Err("the structure of the database could not be read".into()),
            }
        }
        Ok(Self {
            tables: tables.into_values().collect(),
            functions,
        })
    }

    pub fn names(&self) -> Names {
        let mut names = Names::default();
        for t in &self.tables {
            names.insert_table(&t.schema, &t.name, &t.columns);
        }
        names
    }
}

// MARK: what is closed

/// Why something is closed – for the user (Activity), never for the assistant.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Reason {
    Rule(String),
    /// New since an excluded table or column disappeared, or `new-columns: review`.
    Waiting(String),
    /// A view that reads excluded data, or whose definition the login may not read.
    View(String),
    /// Not a rule itself but a way around them (statistics with values, SQL in a string, …).
    Unchecked(String),
}

impl Reason {
    pub fn text(&self) -> String {
        match self {
            Self::Rule(r) => format!("rule {r}"),
            Self::Waiting(n) => format!("{n} is new and waits for your review"),
            Self::View(n) => format!("the view {n} reads excluded data (or its definition is not readable)"),
            Self::Unchecked(why) => format!("{why} – not possible with data rules"),
        }
    }
}

/// A statement that was refused: `text` for the assistant (neutral), `reason` for the user.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Refusal {
    pub text: String,
    pub reason: Reason,
}

/// A statement an assistant may send. Only made here, so no tool can forget the check.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AiStatement(String);

impl AiStatement {
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Refused {
    /// The read-only check.
    ReadOnly(String),
    Rules(Refusal),
}

/// The way every SQL text of an assistant takes to the server: read-only check → data rules → read-only check again as
/// the last step (`30-ssh-security-keys.md` → Data tab: nothing is changed after it).
pub fn statement(sql: &str, engine: DatabaseEngine, guard: Option<&Guard>) -> Result<AiStatement, Refused> {
    let read_only = |r: read_only::Rejection| Refused::ReadOnly(r.message);
    let checked = read_only::check(sql, engine).map_err(read_only)?;
    let Some(guard) = guard else {
        return Ok(AiStatement(checked));
    };
    guard.check(&checked).map_err(Refused::Rules)?;
    let last = read_only::check(&checked, engine).map_err(read_only)?;
    if last != checked {
        return Err(Refused::ReadOnly("the statement cannot be checked".into()));
    }
    Ok(AiStatement(last))
}

#[derive(Debug, Clone)]
struct Entry {
    schema: String,
    name: String,
    closed: Option<Reason>,
    /// Lower-case name → why.
    hidden: BTreeMap<String, Reason>,
    columns: Vec<String>,
}

impl Entry {
    fn guarded(&self) -> bool {
        !self.hidden.is_empty()
    }

    fn is(&self, schema: &str, name: &str) -> bool {
        self.schema.eq_ignore_ascii_case(schema) && self.name.to_lowercase() == name.to_lowercase()
    }
}

/// The rules applied to one structure.
#[derive(Debug, Clone)]
pub struct Guard {
    engine: DatabaseEngine,
    /// By lower-case table name.
    entries: BTreeMap<String, Vec<Entry>>,
    schemas: BTreeSet<String>,
    functions: BTreeSet<String>,
    all_columns: BTreeSet<String>,
}

impl Guard {
    pub fn new(engine: DatabaseEngine, structure: &DbStructure, rules: &[DataRule], waiting: &Names) -> Self {
        let mut guard = Self {
            engine,
            entries: BTreeMap::new(),
            schemas: structure.tables.iter().map(|t| t.schema.to_lowercase()).collect(),
            functions: structure.functions.clone(),
            all_columns: BTreeSet::new(),
        };
        let index: BTreeMap<(&str, &str), &DbTable> = structure
            .tables
            .iter()
            .map(|t| ((t.schema.as_str(), t.name.as_str()), t))
            .collect();
        for t in &structure.tables {
            // a partition is read on its own as well: the rules of every table above it count
            let mut line = vec![t];
            let mut i = 0;
            while i < line.len() {
                for (s, n) in &line[i].parents {
                    if let Some(p) = index.get(&(s.as_str(), n.as_str()))
                        && !line.iter().any(|x| std::ptr::eq(*x, *p))
                    {
                        line.push(p);
                    }
                }
                i += 1;
            }
            let closed = line
                .iter()
                .find_map(|x| rules.iter().find(|r| r.matches_table(&x.schema, &x.name)))
                .map(|r| Reason::Rule(r.text().to_owned()))
                .or_else(|| {
                    waiting
                        .table_is_new(&t.schema, &t.name)
                        .then(|| Reason::Waiting(format!("{}.{}", t.schema, t.name)))
                });
            let mut hidden = BTreeMap::new();
            for (c, _) in &t.columns {
                guard.all_columns.insert(c.to_lowercase());
                let reason = line
                    .iter()
                    .find_map(|x| rules.iter().find(|r| r.matches_column(&x.schema, &x.name, c)))
                    .map(|r| Reason::Rule(r.text().to_owned()))
                    .or_else(|| {
                        waiting
                            .has_column(&t.schema, &t.name, c)
                            .then(|| Reason::Waiting(format!("{}.{}.{c}", t.schema, t.name)))
                    });
                if let Some(reason) = reason {
                    hidden.insert(c.to_lowercase(), reason);
                }
            }
            guard.entries.entry(t.name.to_lowercase()).or_default().push(Entry {
                schema: t.schema.clone(),
                name: t.name.clone(),
                closed,
                hidden,
                columns: t.columns.iter().map(|(c, _)| c.clone()).collect(),
            });
        }
        guard.close_views(structure);
        guard
    }

    /// A view passes excluded data on under any name: it is closed when its own SELECT would be refused – also through
    /// another closed view, hence the repetition.
    fn close_views(&mut self, structure: &DbStructure) {
        let views: Vec<&DbTable> = structure.tables.iter().filter(|t| t.view.is_some()).collect();
        loop {
            let mut changed = false;
            for v in &views {
                let open = self
                    .entries
                    .get(&v.name.to_lowercase())
                    .is_some_and(|e| e.iter().any(|e| e.is(&v.schema, &v.name) && e.closed.is_none()));
                if !open {
                    continue;
                }
                let sql = v.view.as_deref().unwrap_or_default().trim();
                if sql.is_empty() || self.check(sql).is_err() {
                    for e in self.entries.get_mut(&v.name.to_lowercase()).into_iter().flatten() {
                        if e.is(&v.schema, &v.name) {
                            e.closed = Some(Reason::View(format!("{}.{}", v.schema, v.name)));
                        }
                    }
                    changed = true;
                }
            }
            if !changed {
                return;
            }
        }
    }

    fn entry(&self, schema: &str, table: &str) -> Option<&Entry> {
        self.entries
            .get(&table.to_lowercase())?
            .iter()
            .find(|e| e.is(schema, table))
    }

    /// Why a table is closed (`describe_table`, keys, `browse_table`).
    pub fn table_closed(&self, schema: &str, table: &str) -> Option<&Reason> {
        self.entry(schema, table)?.closed.as_ref()
    }

    pub fn column_hidden(&self, schema: &str, table: &str, column: &str) -> bool {
        self.entry(schema, table)
            .is_some_and(|e| e.closed.is_some() || e.hidden.contains_key(&column.to_lowercase()))
    }

    /// The columns an assistant may read – `None` when the table has no excluded ones (`SELECT *` is fine).
    pub fn open_columns(&self, schema: &str, table: &str) -> Option<Vec<String>> {
        let e = self.entry(schema, table).filter(|e| e.guarded())?;
        Some(open(e))
    }

    /// Closed views, so the stored catalog leaves them out too.
    pub fn closed_views(&self) -> Vec<(String, String)> {
        self.entries
            .values()
            .flatten()
            .filter(|e| matches!(e.closed, Some(Reason::View(_))))
            .map(|e| (e.schema.clone(), e.name.clone()))
            .collect()
    }

    /// The default database of a request: unqualified names would reach the server's own tables.
    pub fn check_database(&self, database: Option<&str>) -> Result<(), Refusal> {
        match database {
            Some(d) if self.engine.is_mysql() && DENIED_SCHEMAS.contains(&d.to_lowercase().as_str()) => {
                Err(unchecked(d, &format!("the server's own database {d}")))
            }
            _ => Ok(()),
        }
    }
}

fn open(e: &Entry) -> Vec<String> {
    e.columns
        .iter()
        .filter(|c| !e.hidden.contains_key(&c.to_lowercase()))
        .cloned()
        .collect()
}

/// A table of the catalog for [`grants`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GrantTable {
    pub schema: String,
    pub table: String,
    pub view: bool,
    pub columns: Vec<String>,
}

/// GRANT statements for a database user that may read only what the rules leave open – the hard limit behind them.
/// MoleCP never runs them.
pub fn grants(engine: DatabaseEngine, tables: &[GrantTable], rules: &[DataRule]) -> String {
    let id = |n: &str| crate::quote::identifier(n, engine);
    let user = if engine.is_mysql() {
        "'ai_reader'@'%'"
    } else {
        "ai_reader"
    };
    let mut out = vec![
        "-- Read access for AI assistants without the excluded tables and columns.".to_owned(),
        format!("-- Create the user {user} first, then use its login for this database in MoleCP."),
    ];
    let mut views = Vec::new();
    let mut schemas = BTreeSet::new();
    let mut lines = Vec::new();
    for GrantTable {
        schema,
        table,
        view,
        columns,
    } in tables
    {
        if rules.iter().any(|r| r.matches_table(schema, table)) {
            continue;
        }
        let name = format!("{}.{}", id(schema), id(table));
        if *view {
            views.push(format!("-- GRANT SELECT ON {name} TO {user};"));
            continue;
        }
        schemas.insert(schema.clone());
        let open: Vec<String> = columns
            .iter()
            .filter(|c| !rules.iter().any(|r| r.matches_column(schema, table, c)))
            .map(|c| id(c))
            .collect();
        if open.len() == columns.len() {
            lines.push(format!("GRANT SELECT ON {name} TO {user};"));
        } else if !open.is_empty() {
            lines.push(format!("GRANT SELECT ({}) ON {name} TO {user};", open.join(", ")));
        }
    }
    if engine == DatabaseEngine::Postgresql {
        out.extend(
            schemas
                .iter()
                .map(|s| format!("GRANT USAGE ON SCHEMA {} TO {user};", id(s))),
        );
    }
    out.extend(lines);
    if !views.is_empty() {
        out.push("-- Views read with their owner's rights – check each one before you allow it:".to_owned());
        out.extend(views);
    }
    out.join("\n") + "\n"
}

// MARK: the statement

/// Names (by prefix) that lead to the data without naming table and column: SQL in a string, files, statistics and
/// activity with sample values or other statements.
const DENIED_PREFIXES: [&str; 15] = [
    "query_to_xml",
    "table_to_xml",
    "schema_to_xml",
    "database_to_xml",
    "cursor_to_xml",
    "dblink",
    "crosstab",
    "pg_read_",
    "pg_stats",
    "pg_statistic",
    "pg_stat_statements",
    "pg_stat_get_",
    "pg_logical_",
    "pg_largeobject",
    "innodb_",
];
const DENIED_NAMES: [&str; 19] = [
    "ts_stat",
    "ts_rewrite",
    "connectby",
    "xpath_table",
    "xpath_nodeset",
    "get_raw_page",
    "heap_page_items",
    "heap_page_item_attrs",
    "bt_page_items",
    "lo_get",
    "lo_open",
    "loread",
    "lo_export",
    "load_file",
    "pg_stat_activity",
    "column_statistics",
    "column_stats",
    "processlist",
    "user_statistics",
];
const DENIED_SCHEMAS: [&str; 3] = ["mysql", "performance_schema", "sys"];

/// What may follow a table (and its alias).
const AFTER_TABLE: [&str; 26] = [
    "where",
    "join",
    "inner",
    "left",
    "right",
    "full",
    "cross",
    "on",
    "using",
    "group",
    "order",
    "limit",
    "having",
    "union",
    "except",
    "intersect",
    "offset",
    "fetch",
    "window",
    "natural",
    "straight_join",
    "for",
    "lock",
    "set",
    "minus",
    "procedure",
];
/// Second word of a SHOW that only tells names and settings.
const HARMLESS_SHOW: [&str; 21] = [
    "tables",
    "databases",
    "schemas",
    "columns",
    "fields",
    "index",
    "indexes",
    "keys",
    "create",
    "table",
    "variables",
    "session",
    "global",
    "character",
    "charset",
    "collation",
    "engines",
    "plugins",
    "warnings",
    "errors",
    "full",
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum K {
    Word,
    Quoted,
    Str,
    Num,
    Punct,
}

#[derive(Debug)]
struct Tok {
    kind: K,
    /// Names in lower case and without quotes.
    text: String,
    keyword: bool,
}

impl Tok {
    fn name(&self) -> bool {
        matches!(self.kind, K::Word | K::Quoted)
    }
}

fn unquoted(text: &str, quote: char) -> String {
    let inner = text.strip_prefix(quote).unwrap_or(text);
    inner
        .strip_suffix(quote)
        .unwrap_or(inner)
        .replace(&format!("{quote}{quote}"), &quote.to_string())
        .to_lowercase()
}

/// The lexer's tokens plus every character between them (it leaves punctuation out).
fn tokens(sql: &str, engine: DatabaseEngine) -> Vec<Tok> {
    let u = utf16(sql);
    let mut out = Vec::new();
    let between = |out: &mut Vec<Tok>, from: usize, to: usize| {
        // other white space stays a token: PostgreSQL and MySQL read U+00A0 as part of a name
        for c in substring(&u, from, to - from)
            .chars()
            .filter(|c| !c.is_ascii_whitespace())
        {
            out.push(Tok {
                kind: K::Punct,
                text: c.to_string(),
                keyword: false,
            });
        }
    };
    let mut at = 0;
    for t in lexer::tokens_utf16(&u, engine) {
        between(&mut out, at, t.range.location);
        at = t.range.end();
        let mut text = substring(&u, t.range.location, t.range.length);
        // the lexer reads `@phone` as a MySQL variable – on PostgreSQL it is the operator @ (absolute value) and a column
        while engine == DatabaseEngine::Postgresql && text.starts_with('@') {
            text.remove(0);
            out.push(Tok {
                kind: K::Punct,
                text: "@".into(),
                keyword: false,
            });
        }
        let (kind, text) = match t.kind {
            TokenKind::Comment => continue,
            TokenKind::Semicolon => (K::Punct, text),
            TokenKind::Number => (K::Num, text),
            // the server's sql_mode (ANSI_QUOTES) decides whether MySQL reads "x" as a string or a name – count it as a name
            TokenKind::String if text.starts_with('"') => (K::Quoted, unquoted(&text, '"')),
            TokenKind::String => (K::Str, text),
            TokenKind::QuotedIdentifier if text.starts_with('`') => (K::Quoted, unquoted(&text, '`')),
            TokenKind::QuotedIdentifier => (K::Quoted, unquoted(&text, '"')),
            TokenKind::Keyword | TokenKind::Function | TokenKind::Identifier => (K::Word, text.to_lowercase()),
        };
        let keyword = kind == K::Word && lexer::is_keyword(&text);
        out.push(Tok { kind, text, keyword });
    }
    between(&mut out, at, u.len());
    out
}

fn refusal(name: &str, reason: Reason) -> Refusal {
    Refusal {
        text: format!("{name} is not available."),
        reason,
    }
}

fn unchecked(name: &str, why: &str) -> Refusal {
    refusal(name, Reason::Unchecked(why.to_owned()))
}

/// A form the check does not follow: says what to write instead.
fn unclear(text: String) -> Refusal {
    Refusal {
        reason: Reason::Unchecked(text.clone()),
        text,
    }
}

/// Parentheses and SELECT levels of a statement.
struct Levels {
    /// The innermost open parenthesis around each token.
    around: Vec<Option<usize>>,
    /// Closing parenthesis per opening one.
    close: BTreeMap<usize, usize>,
    /// Number of the SELECT level each token belongs to (`(SELECT …)` opens one, other parentheses do not).
    level: Vec<usize>,
}

impl Levels {
    fn of(t: &[Tok]) -> Self {
        let mut stack: Vec<(usize, usize)> = Vec::new();
        let (mut around, mut close, mut level) = (Vec::new(), BTreeMap::new(), Vec::new());
        let mut count = 0;
        for (i, x) in t.iter().enumerate() {
            let punct = |c: &str| x.kind == K::Punct && x.text == c;
            if punct(")")
                && let Some((open, _)) = stack.pop()
            {
                close.insert(open, i);
            }
            around.push(stack.last().map(|s| s.0));
            level.push(stack.last().map_or(0, |s| s.1));
            if punct("(") {
                let inner = if starts_select(t, i + 1) {
                    count += 1;
                    count
                } else {
                    stack.last().map_or(0, |s| s.1)
                };
                stack.push((i, inner));
            }
        }
        Self { around, close, level }
    }
}

fn starts_select(t: &[Tok], i: usize) -> bool {
    t.get(i)
        .is_some_and(|x| x.kind == K::Word && matches!(x.text.as_str(), "select" | "with"))
}

/// One pass over a statement.
struct Pass<'a> {
    guard: &'a Guard,
    t: &'a [Tok],
    levels: Levels,
    /// `(` that only group joins: `FROM (a JOIN b)`.
    join_parens: BTreeSet<usize>,
    used: Vec<&'a Entry>,
    /// Names that stand for a row of a table with excluded columns: its alias, or its name.
    rows: BTreeSet<String>,
    /// Tokens that are such a table or its alias at the place where it is introduced.
    placed: BTreeSet<usize>,
    /// SELECT levels that read such a table.
    guarded_levels: BTreeSet<usize>,
    /// Table names used without alias.
    bare: BTreeSet<String>,
    /// Harmless-looking uses of a table's name (`ORDER BY customers`) – only fine when the name is no row.
    loose: Vec<String>,
}

impl Guard {
    fn check(&self, sql: &str) -> Result<(), Refusal> {
        let t = tokens(sql, self.engine);
        self.ways_around(&t)?;
        let first = t.first().map_or("", |x| x.text.as_str());
        let selects = t.iter().any(|x| x.kind == K::Word && x.text == "select");
        if !(matches!(first, "select" | "with" | "(") || first == "explain" && selects) {
            return self.other_statement(&t);
        }
        let mut pass = Pass {
            guard: self,
            t: &t,
            levels: Levels::of(&t),
            join_parens: BTreeSet::new(),
            used: Vec::new(),
            rows: BTreeSet::new(),
            placed: BTreeSet::new(),
            guarded_levels: BTreeSet::new(),
            bare: BTreeSet::new(),
            loose: Vec::new(),
        };
        pass.find_join_parens();
        for i in 0..t.len() {
            pass.table(i)?;
        }
        if let Some(name) = pass.loose.iter().find(|n| pass.bare.contains(*n)) {
            return Err(pass.whole_row(name));
        }
        if pass.used.is_empty() {
            return Ok(());
        }
        for i in 0..t.len() {
            pass.star(i)?;
            pass.name(i)?;
        }
        Ok(())
    }

    /// Independent of any table: other ways to the values.
    fn ways_around(&self, t: &[Tok]) -> Result<(), Refusal> {
        let postgres = self.engine == DatabaseEngine::Postgresql;
        // characters outside strings and names that our lexer and the server may read differently: other white space, a
        // dollar quote the lexer did not see as one, `{OJ a LEFT JOIN b …}`
        let odd = |x: &&Tok| x.kind == K::Punct && (!x.text.is_ascii() || matches!(x.text.as_str(), "$" | "{" | "}"));
        if let Some(x) = t.iter().find(odd) {
            return Err(unclear(format!("“{}” cannot be checked here.", x.text)));
        }
        for (i, x) in t.iter().enumerate().filter(|(_, x)| x.name()) {
            let next = t.get(i + 1).map_or("", |n| n.text.as_str());
            let after_dot = i > 0 && t[i - 1].text == ".";
            // characters a server may fold to an ASCII letter (`emaİl` is `email` for MySQL), and white space that is part
            // of a name for the server
            let odd =
                |c: char| "\u{130}\u{131}\u{17f}\u{212a}\u{307}".contains(c) || !c.is_ascii() && c.is_whitespace();
            if x.text.chars().any(odd) {
                return Err(unclear(format!("The name {} cannot be checked.", x.text)));
            }
            if DENIED_PREFIXES.iter().any(|p| x.text.starts_with(p)) || DENIED_NAMES.contains(&x.text.as_str()) {
                return Err(unchecked(&x.text, &x.text));
            }
            if next == "." && !after_dot && DENIED_SCHEMAS.contains(&x.text.as_str()) {
                return Err(unchecked(&x.text, &format!("the server's own schema {}", x.text)));
            }
            // own functions may read any table; PostgreSQL also calls one as `row.function`
            if self.functions.contains(&x.text)
                && (next == "(" || postgres && after_dot && !self.all_columns.contains(&x.text))
            {
                return Err(unchecked(
                    &format!("The function {}", x.text),
                    &format!("the function {}", x.text),
                ));
            }
            // U&"\0065mail" writes a name in escapes
            if postgres && x.text == "u" && next == "&" && t.get(i + 2).is_some_and(|n| n.kind == K::Quoted) {
                return Err(unclear("Names written as U&\"…\" are not available.".into()));
            }
        }
        Ok(())
    }

    /// SHOW, DESCRIBE, …: names and settings only, and no table with rules.
    fn other_statement(&self, t: &[Tok]) -> Result<(), Refusal> {
        for x in t.iter().filter(|x| x.name()) {
            for e in self.entries.get(&x.text).into_iter().flatten() {
                if let Some(reason) = &e.closed {
                    return Err(refusal(&x.text, reason.clone()));
                }
                if e.guarded() {
                    return Err(unclear(format!("Use describe_table for {}.", e.name)));
                }
            }
        }
        let word = |i: usize| t.get(i).map_or("", |x| x.text.as_str());
        let harmless = match word(0) {
            "show" => self.engine == DatabaseEngine::Postgresql || HARMLESS_SHOW.contains(&word(1)),
            "describe" | "desc" | "explain" => t.len() > 1 && word(1) != "for",
            _ => false,
        };
        if harmless {
            Ok(())
        } else {
            Err(unclear("This statement is not available here – use SELECT.".into()))
        }
    }
}

impl<'a> Pass<'a> {
    fn text(&self, i: usize) -> &str {
        self.t.get(i).map_or("", |x| x.text.as_str())
    }

    /// The text `back` tokens before `i`.
    fn before(&self, i: usize, back: usize) -> &str {
        i.checked_sub(back).map_or("", |k| self.text(k))
    }

    fn is_name(&self, i: usize) -> bool {
        self.t.get(i).is_some_and(Tok::name)
    }

    /// Is a FROM / JOIN / comma at `i` part of a FROM clause – and not of `EXTRACT(year FROM x)`, `f(a, b)` or
    /// `x IS DISTINCT FROM y`?
    fn in_from_clause(&self, i: usize) -> bool {
        let distinct_from =
            self.text(i) == "from" && self.before(i, 1) == "distinct" && matches!(self.before(i, 2), "is" | "not");
        let inside = match self.levels.around[i] {
            None => true,
            Some(open) => starts_select(self.t, open + 1) || self.join_parens.contains(&open),
        };
        !distinct_from && inside
    }

    fn find_join_parens(&mut self) {
        for i in 1..self.t.len() {
            if self.t[i].kind != K::Punct || self.text(i) != "(" || starts_select(self.t, i + 1) {
                continue;
            }
            let prev = self.before(i, 1);
            let source = matches!(prev, "from" | "join" | "straight_join") && self.in_from_clause(i - 1)
                || prev == "(" && self.join_parens.contains(&(i - 1));
            if source {
                self.join_parens.insert(i);
            }
        }
    }

    fn whole_row(&self, name: &str) -> Refusal {
        unclear(format!(
            "{name} as a whole row is not available – name the columns. {}",
            self.columns_hint()
        ))
    }

    /// "customers: id, country" – so the next try works.
    fn columns_hint(&self) -> String {
        let lists: Vec<String> = self
            .used
            .iter()
            .map(|e| {
                let mut list = open(e);
                let more = list.len().saturating_sub(60);
                list.truncate(60);
                let rest = if more > 0 {
                    format!(", … ({more} more)")
                } else {
                    String::new()
                };
                format!("Columns of {}.{}: {}{rest}", e.schema, e.name, list.join(", "))
            })
            .collect();
        lists.join(" · ")
    }

    /// Token `i` as the name of a table: closed → refused; with excluded columns → it must stand where a table stands.
    fn table(&mut self, i: usize) -> Result<(), Refusal> {
        if !self.is_name(i) {
            return Ok(());
        }
        let guard = self.guard;
        let Some(all) = guard.entries.get(self.text(i)) else {
            return Ok(());
        };
        let name = self.text(i).to_owned();
        let qualified = self.before(i, 1) == "." && i >= 2 && self.is_name(i - 2);
        if qualified && !guard.schemas.contains(self.before(i, 2)) {
            return Ok(()); // `o.customers` – a column
        }
        let schema = qualified.then(|| self.before(i, 2).to_owned());
        let start = if qualified { i - 2 } else { i };
        let meant: Vec<&'a Entry> = all
            .iter()
            .filter(|e| schema.as_ref().is_none_or(|s| e.schema.to_lowercase() == *s))
            .collect();
        if meant.iter().all(|e| e.closed.is_none() && !e.guarded()) {
            return Ok(());
        }
        let prev = self.before(start, 1).to_owned();
        let next = self.text(i + 1).to_owned();
        // `COUNT(*) AS customers`: the name of a result
        if prev == "as" && !qualified && next != "." && next != "(" {
            return Ok(());
        }
        let introduces = matches!(
            prev.as_str(),
            "from" | "join" | "straight_join" | "only" | "table" | "," | "("
        );
        if let Some(e) = meant.iter().find(|e| e.closed.is_some()) {
            // a column that is named like the closed table
            if !qualified && !introduces && next != "." && guard.all_columns.contains(&name) {
                return Ok(());
            }
            if let Some(reason) = &e.closed {
                let shown = schema.map_or_else(|| name.clone(), |s| format!("{s}.{name}"));
                let mut refused = refusal(&shown, reason.clone());
                if !qualified && all.iter().any(|e| e.closed.is_none()) {
                    refused.text.push_str(" Write tables as schema.table.");
                }
                return Err(refused);
            }
        }
        for e in &meant {
            if !self.used.iter().any(|u| std::ptr::eq(*u, *e)) {
                self.used.push(e);
            }
        }
        self.introduced(i, start, &name, &prev, &next, qualified)
    }

    /// A table with excluded columns: where it stands, its alias, and what follows.
    fn introduced(
        &mut self,
        i: usize,
        start: usize,
        name: &str,
        prev: &str,
        next: &str,
        qualified: bool,
    ) -> Result<(), Refusal> {
        if next == "." {
            self.rows.insert(name.to_owned()); // `customers.id`
            return Ok(());
        }
        let mysql = self.guard.engine.is_mysql();
        let source = start > 0
            && match prev {
                "from" | "join" | "straight_join" => self.in_from_clause(start - 1),
                "only" => matches!(self.before(start, 2), "from" | "join") && self.in_from_clause(start - 2),
                // `SELECT a, customers FROM customers` is the whole row on PostgreSQL
                "," => (qualified || mysql) && self.in_from_clause(start - 1),
                "(" => self.join_parens.contains(&(start - 1)),
                _ => false,
            };
        if !source {
            // a result or a column of that name; when it is a row after all, `loose` finds it
            let column = !matches!(prev, "from" | "join" | "straight_join" | "only" | "table" | "," | "(")
                && self.guard.all_columns.contains(name);
            if prev == "by" || column {
                self.loose.push(name.to_owned());
                return Ok(());
            }
            return Err(unclear(format!(
                "{name} is used in a way that cannot be checked – write FROM schema.{name}."
            )));
        }
        self.placed.insert(i);
        self.guarded_levels.insert(self.levels.level[i]);
        let mut n = i + 1;
        if self.text(n) == "as" {
            n += 1;
        }
        let index_hint = |s: &Self, n: usize| {
            mysql && matches!(s.text(n), "use" | "force" | "ignore") && matches!(s.text(n + 1), "index" | "key")
        };
        let alias = self.t.get(n).is_some_and(|x| {
            x.kind == K::Quoted || x.kind == K::Word && !x.keyword && !AFTER_TABLE.contains(&x.text.as_str())
        }) && !index_hint(self, n);
        if alias {
            let alias = self.text(n).to_owned();
            self.rows.insert(alias);
            self.placed.insert(n);
            n += 1;
        } else {
            self.rows.insert(name.to_owned());
            self.bare.insert(name.to_owned());
        }
        let follows = self.t.get(n).is_none_or(|x| {
            x.kind == K::Punct && matches!(x.text.as_str(), ")" | "," | ";")
                || x.kind == K::Word && AFTER_TABLE.contains(&x.text.as_str())
        });
        if !follows && !index_hint(self, n) {
            return Err(unclear(format!(
                "“{}” after {name} cannot be checked – write FROM schema.{name} AS alias.",
                self.text(n)
            )));
        }
        // `FROM (customers JOIN orders …) AS j`: j is a row with the excluded columns
        let mut around = self.levels.around[i];
        while let Some(open) = around.filter(|o| self.join_parens.contains(o)) {
            let after = self.levels.close.get(&open).map_or(self.t.len(), |c| c + 1);
            let named = self.t.get(after).is_some_and(|x| {
                x.text == "as" || x.kind == K::Quoted || x.kind == K::Word && !AFTER_TABLE.contains(&x.text.as_str())
            });
            if named {
                return Err(unclear("A name for a join in parentheses is not available.".into()));
            }
            around = self.levels.around[open];
        }
        Ok(())
    }

    /// `*` – fine as multiplication, `COUNT(*)`, `EXISTS (SELECT * …)` and for tables without excluded columns.
    fn star(&self, i: usize) -> Result<(), Refusal> {
        if self.t[i].kind != K::Punct || self.text(i) != "*" {
            return Ok(());
        }
        let prev = i.checked_sub(1).and_then(|k| self.t.get(k));
        let next = self.t.get(i + 1);
        let begins = |x: &Tok| match x.kind {
            K::Punct => matches!(x.text.as_str(), "(" | "-" | "+" | "@" | ":"),
            K::Word => x.text == "case" || !x.keyword,
            _ => true,
        };
        let ends = |x: &Tok| match x.kind {
            K::Punct => matches!(x.text.as_str(), ")" | "]"),
            K::Word => x.text == "end" || !x.keyword,
            _ => true,
        };
        if prev.is_some_and(ends) && next.is_some_and(begins) {
            return Ok(());
        }
        if self.before(i, 1) == "(" && self.text(i + 1) == ")" && self.before(i, 2) == "count" {
            return Ok(());
        }
        let exists = self.before(i, 1) == "select" && self.before(i, 2) == "(" && self.before(i, 3) == "exists";
        if exists && self.text(i + 1) == "from" {
            return Ok(());
        }
        let allowed = if self.before(i, 1) == "." {
            i >= 2 && self.is_name(i - 2) && !self.rows.contains(self.before(i, 2))
        } else {
            !self.guarded_levels.contains(&self.levels.level[i])
        };
        if allowed {
            return Ok(());
        }
        Err(Refusal {
            text: format!(
                "SELECT * is not available here – name the columns. {}",
                self.columns_hint()
            ),
            reason: Reason::Unchecked("SELECT * on a table with excluded columns".into()),
        })
    }

    /// Excluded columns, whole rows and forms that name columns without naming them.
    fn name(&self, i: usize) -> Result<(), Refusal> {
        if !self.is_name(i) {
            return Ok(());
        }
        let name = self.text(i);
        let (prev, next) = (self.before(i, 1), self.text(i + 1));
        if name == "natural" && self.t[i].kind == K::Word {
            return Err(unclear("NATURAL JOIN is not available here – write JOIN … ON.".into()));
        }
        // the name of a result column
        if prev == "as" && next != "." && next != "(" && !self.placed.contains(&i) {
            return Ok(());
        }
        let qualifier = (prev == "." && i >= 2 && self.is_name(i - 2)).then(|| self.before(i, 2));
        if let Some(reason) = self.used.iter().find_map(|e| e.hidden.get(name)) {
            // `n.email` of another table, whose own rules were checked at its place
            let other = qualifier.is_some_and(|q| !self.rows.contains(q) && !self.guard.schemas.contains(q));
            // the alias of the table itself: `FROM customers AS email`
            if !other && !self.placed.contains(&i) {
                return Err(refusal(name, reason.clone()));
            }
        }
        if !self.rows.contains(name) || self.placed.contains(&i) {
            return Ok(());
        }
        let known = |c: &str| {
            self.used
                .iter()
                .any(|e| e.columns.iter().any(|x| x.to_lowercase() == c))
        };
        if qualifier.is_some() && known(name) {
            return Ok(()); // `o.c` where c is also an alias
        }
        if next == "." && self.is_name(i + 2) {
            // `c.id` – anything else after the dot may be a function on the whole row (`c.to_jsonb`)
            if known(self.text(i + 2)) {
                return Ok(());
            }
            return Err(unclear(format!(
                "{name}.{} is not a column that is available here. {}",
                self.text(i + 2),
                self.columns_hint()
            )));
        }
        if next == "." && self.text(i + 2) == "*" {
            return Ok(()); // judged by `star`
        }
        // `ORDER BY customers` with an alias on the table: the name of a result
        if prev == "by" && !self.bare.contains(name) && self.guard.entries.contains_key(name) {
            return Ok(());
        }
        Err(self.whole_row(name))
    }
}
