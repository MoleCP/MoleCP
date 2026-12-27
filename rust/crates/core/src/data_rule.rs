//! Data rules for AI assistants (ADR 0083): the `exclude:` entries of a database module (`schema.table`,
//! `schema.table.column`, `*` for a whole part) and the `exclude-fields:` entries of an API module. Shared files come
//! from chat, so the grammar is checked when a file is read (`Connection::problem`); what a rule means for a statement
//! is `molecp_sql::data_rules`, for an API answer `molecp_api::fields` – both use these parsers.
//!
//! Redis has no tables: an entry is a key pattern (`session:*`), or a hash field of such keys (`user:*->password`).
//!
//! Elasticsearch names contain dots, so its entries look like those of Redis: an index pattern (`customers-*`), or a field of
//! such indexes (`customers->contact.email`).
//!
//! Names are compared without case on every engine: stricter than a server that tells `Email` from `email`.

use crate::connections::{Connection, ConnectionsFile, Module, ModuleKind};
use crate::models::DatabaseEngine;

/// Data rules of a database module.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Default)]
pub struct DataRules {
    /// Entries as written in the file (checked by [`DataRule::parse`]).
    pub exclude: Vec<String>,
    /// `new-columns: review` – new tables and columns wait for the user's review.
    pub review_new: bool,
}

impl DataRules {
    pub fn is_empty(&self) -> bool {
        self.exclude.is_empty() && !self.review_new
    }

    pub fn problem(&self, engine: DatabaseEngine) -> Option<String> {
        if self.is_empty() {
            return None;
        }
        if engine == DatabaseEngine::Redis && self.review_new {
            return Some("“new-columns” is not possible for Redis – keys have no fixed structure".to_owned());
        }
        if self.exclude.len() > MAX_RULES {
            return Some(format!("more than {MAX_RULES} “exclude” entries"));
        }
        self.exclude.iter().find_map(|r| Self::check(r, engine).err())
    }

    /// Is this a valid entry for the engine?
    pub fn check(rule: &str, engine: DatabaseEngine) -> Result<(), String> {
        if engine == DatabaseEngine::Redis {
            KeyRule::parse(rule).map(|_| ())
        } else {
            DataRule::parse_for(rule, engine).map(|_| ())
        }
    }
}

/// More entries than this are no hand-made list any more.
pub const MAX_RULES: usize = 1000;

/// One parsed `exclude` entry. `None` = `*`.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct DataRule {
    text: String,
    schema: Option<String>,
    table: Option<String>,
    column: Option<String>,
    /// `Elasticsearch`: `table` is a pattern, `column` a path (`contact.email`) that counts at any depth.
    pattern: bool,
}

fn name_ok(name: &str) -> bool {
    !name.is_empty()
        && name.chars().count() <= 128
        && name.trim() == name
        && !name.chars().any(|c| c.is_control() || "*`\"';\\".contains(c))
}

impl DataRule {
    /// Anything that is not exactly `schema.table` or `schema.table.column` is refused (the file is untrusted).
    pub fn parse(text: &str) -> Result<Self, String> {
        let t = text.trim();
        let bad = |why: &str| Err(format!("invalid data rule “{t}” – {why}"));
        let parts: Vec<&str> = t.split('.').collect();
        if !(2..=3).contains(&parts.len()) {
            return bad("use schema.table or schema.table.column (* for any)");
        }
        let mut names = Vec::new();
        for part in &parts {
            names.push(match *part {
                "*" => None,
                p if name_ok(p) => Some(p.to_lowercase()),
                _ => return bad("a part is a name or *"),
            });
        }
        if names.last().is_some_and(Option::is_none) && names.len() == 3 {
            return bad("for a whole table write schema.table");
        }
        if names.iter().all(Option::is_none) {
            return bad("to close the whole database use ai: off");
        }
        let mut names = names.into_iter();
        Ok(Self {
            text: t.to_owned(),
            schema: names.next().flatten(),
            table: names.next().flatten(),
            column: names.next().flatten(),
            pattern: false,
        })
    }

    /// An entry in the grammar of the engine (`Redis` has its own type, [`KeyRule`]).
    pub fn parse_for(text: &str, engine: DatabaseEngine) -> Result<Self, String> {
        if engine == DatabaseEngine::Elasticsearch {
            Self::parse_index(text)
        } else {
            Self::parse(text)
        }
    }

    /// `customers`, `customers-*` or `customers->contact.email`.
    fn parse_index(text: &str) -> Result<Self, String> {
        let t = text.trim();
        let bad = |why: &str| Err(format!("invalid data rule “{t}” – {why}"));
        let (index, field) = match t.split_once("->") {
            Some((i, f)) => (i, Some(f)),
            None => (t, None),
        };
        let index_ok = !index.is_empty()
            && index.chars().count() <= 255
            && !index
                .chars()
                .any(|c| c.is_control() || c.is_whitespace() || "\\/\"'`<>|,#:[]".contains(c));
        let field_ok = |f: &str| f.chars().count() <= 300 && f.split('.').all(name_ok);
        if !index_ok || !field.is_none_or(field_ok) {
            return bad("use an index like customers-* or a field like customers->email (*->email in every index)");
        }
        let any = index.chars().all(|c| c == '*');
        if field.is_none() && any {
            return bad("to close the whole database use ai: off");
        }
        Ok(Self {
            text: t.to_owned(),
            schema: None,
            table: (!any).then(|| index.to_lowercase()),
            column: field.map(str::to_lowercase),
            pattern: true,
        })
    }

    pub fn text(&self) -> &str {
        &self.text
    }

    /// The rule names a column, not a whole table.
    pub fn is_column(&self) -> bool {
        self.column.is_some()
    }

    /// The rule names a table – one that is not there means the rule is outdated.
    pub fn names_table(&self) -> bool {
        self.table.is_some()
    }

    fn covers(&self, schema: &str, table: &str) -> bool {
        if self.pattern {
            let chars = |s: &str| s.to_lowercase().chars().collect::<Vec<_>>();
            return self.table.as_ref().is_none_or(|p| glob(&chars(p), &chars(table)));
        }
        let same = |rule: &Option<String>, name: &str| rule.as_ref().is_none_or(|r| *r == name.to_lowercase());
        same(&self.schema, schema) && same(&self.table, table)
    }

    /// Does the rule exclude the whole table? Names of `MongoDB` collections may contain a dot: `shop.fs.files` is the
    /// collection `fs.files` as well as the field `files` of `fs`.
    pub fn matches_table(&self, schema: &str, table: &str) -> bool {
        match (&self.table, &self.column) {
            (_, None) => self.covers(schema, table),
            (_, Some(_)) if self.pattern => false,
            (Some(first), Some(rest)) => {
                self.schema.as_ref().is_none_or(|s| *s == schema.to_lowercase())
                    && table
                        .to_lowercase()
                        .split_once('.')
                        .is_some_and(|(a, b)| a == first && b == rest)
            }
            (None, Some(_)) => false,
        }
    }

    /// The column (or document field) the rule excludes in this table, in lower case.
    pub fn column_in(&self, schema: &str, table: &str) -> Option<&str> {
        self.column.as_deref().filter(|_| self.covers(schema, table))
    }

    /// Does the rule exclude this column (a rule for the whole table does not count)?
    pub fn matches_column(&self, schema: &str, table: &str, column: &str) -> bool {
        let column = column.to_lowercase();
        if self.pattern {
            return self.column.as_ref().is_some_and(|c| path_contains(&column, c)) && self.covers(schema, table);
        }
        // nested columns of ClickHouse and fields of MongoDB documents are `contact.email`: a rule for one part means them too
        let named = |c: &String| *c == column || column.split('.').any(|part| part == c);
        self.column.as_ref().is_some_and(named) && self.covers(schema, table)
    }
}

/// Do the parts of `rule` stand next to each other in `path` (`contact.email` in `customer.contact.email.keyword`)?
pub fn path_contains(path: &str, rule: &str) -> bool {
    let path: Vec<&str> = path.split('.').collect();
    let rule: Vec<&str> = rule.split('.').collect();
    path.windows(rule.len()).any(|w| w == rule)
}

/// One parsed `exclude` entry of a Redis module: keys by pattern (`*` = any text, `?` = one character), or one field of
/// the hashes with such keys. Counts in every database of the server.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct KeyRule {
    text: String,
    pattern: Vec<char>,
    field: Option<String>,
}

/// Stands for "more text" at the end of a key group – only `*` covers it, `?` does not.
const REST: char = '\0';

fn glob(pattern: &[char], text: &[char]) -> bool {
    // the last `*` and how much of the text it has taken – no recursion, a pattern comes from a shared file
    let (mut p, mut t, mut star) = (0, 0, None);
    while t < text.len() {
        match pattern.get(p) {
            Some('*') => {
                star = Some((p, t));
                p += 1;
            }
            Some('?') if text[t] != REST => {
                p += 1;
                t += 1;
            }
            Some(c) if *c == text[t] => {
                p += 1;
                t += 1;
            }
            _ => match star {
                Some((at, taken)) => {
                    star = Some((at, taken + 1));
                    p = at + 1;
                    t = taken + 1;
                }
                None => return false,
            },
        }
    }
    pattern[p..].iter().all(|c| *c == '*')
}

impl KeyRule {
    pub fn parse(text: &str) -> Result<Self, String> {
        let t = text.trim();
        let bad = |why: &str| Err(format!("invalid key rule “{t}” – {why}"));
        let (pattern, field) = match t.split_once("->") {
            Some((p, f)) => (p, Some(f)),
            None => (t, None),
        };
        if t.chars().count() > 300 || t.chars().any(char::is_control) {
            return bad("too long or with control characters");
        }
        if pattern.is_empty() || field.is_some_and(|f| f.is_empty() || f.contains('*')) {
            return bad("use a key pattern like session:* or a hash field like user:*->password");
        }
        if pattern.contains(['[', ']', '\\']) {
            return bad("only * and ? are possible in a key pattern");
        }
        if field.is_none() && pattern.chars().all(|c| c == '*') {
            return bad("to close the whole database use ai: off");
        }
        Ok(Self {
            text: t.to_owned(),
            pattern: pattern.to_lowercase().chars().collect(),
            field: field.map(str::to_lowercase),
        })
    }

    pub fn text(&self) -> &str {
        &self.text
    }

    /// The hash field the rule names; `None` = the whole key.
    pub fn field(&self) -> Option<&str> {
        self.field.as_deref()
    }

    pub fn matches_key(&self, key: &str) -> bool {
        glob(&self.pattern, &key.to_lowercase().chars().collect::<Vec<_>>())
    }

    /// Does the pattern cover every key of a group of the catalog (`user:*`, special characters escaped)?
    pub fn covers_group(&self, group: &str) -> bool {
        let (head, rest) = group.strip_suffix('*').map_or((group, false), |h| (h, true));
        let mut text = Vec::new();
        let mut chars = head.chars();
        while let Some(c) = chars.next() {
            let c = if c == '\\' { chars.next().unwrap_or(c) } else { c };
            text.extend(c.to_lowercase());
        }
        if rest {
            text.push(REST);
        }
        glob(&self.pattern, &text)
    }
}

/// One parsed `exclude-fields` entry: a field name at any depth, or the end of a path (`customer.iban`).
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct FieldRule {
    text: String,
    segments: Vec<String>,
}

impl FieldRule {
    pub fn parse(text: &str) -> Result<Self, String> {
        let t = text.trim();
        // `invoices[].total` as the field list shows it: arrays are no level of their own
        let segments: Vec<String> = t.replace("[]", "").split('.').map(str::to_lowercase).collect();
        if t.chars().count() > 300 || segments.iter().any(|s| !name_ok(s)) {
            return Err(format!(
                "invalid field rule “{t}” – use a field name or a path like customer.iban"
            ));
        }
        Ok(Self {
            text: t.to_owned(),
            segments,
        })
    }

    pub fn text(&self) -> &str {
        &self.text
    }

    /// Does the rule cover the field at `path` (object keys from the top, arrays left out)?
    pub fn matches(&self, path: &[String]) -> bool {
        path.len() >= self.segments.len()
            && path[path.len() - self.segments.len()..]
                .iter()
                .zip(&self.segments)
                .all(|(p, s)| p.to_lowercase() == *s)
    }

    /// Does a request parameter carry this field's name? A filter on a hidden field reveals its values.
    pub fn names(&self, parameter: &str) -> bool {
        let p = parameter.to_lowercase();
        // `customer.iban`, `customer[iban]`, `filter[iban]`, `iban__startswith`, `iban[gte]`
        self.segments.last().is_some_and(|s| {
            p == *s || p.split(['.', '[', ']', ':']).any(|part| part == s) || p.split("__").any(|part| part == s)
        })
    }
}

/// The module of `list` that `module` became: same type and name, else the same data under another name (a renamed
/// module without its rules must not pass as a new one).
pub fn counterpart<'a>(module: &Module, list: &'a [Module]) -> Option<&'a Module> {
    let same_data = |m: &&Module| match (&m.kind, &module.kind) {
        (ModuleKind::Database(a), ModuleKind::Database(b)) => a.target == b.target && a.engine == b.engine,
        (ModuleKind::Api(a), ModuleKind::Api(b)) => a.base_url == b.base_url,
        _ => false,
    };
    list.iter()
        .find(|m| m.kind.type_name() == module.kind.type_name() && m.kind.name() == module.kind.name())
        .or_else(|| list.iter().find(same_data))
}

/// The connection as AI assistants see it in `read_config`: without its data rules.
pub fn hidden_in(c: &Connection) -> Connection {
    let mut c = c.clone();
    for m in &mut c.modules {
        match &mut m.kind {
            ModuleKind::Database(d) => d.rules = DataRules::default(),
            ModuleKind::Api(a) => a.exclude_fields.clear(),
            _ => {}
        }
    }
    c
}

/// A connection an AI assistant proposed gets the data rules of the current one. Refused when it brings own ones, or
/// removes / renames a module that has some: the way around a rule must not be a proposal.
pub fn keep(old: Option<&Connection>, new: &mut Connection) -> Result<(), String> {
    if !new.data_rules().is_empty() {
        return Err(
            "“exclude” of a database, “new-columns” and “exclude-fields” are set by the user only – leave them out"
                .to_owned(),
        );
    }
    let Some(old) = old else { return Ok(()) };
    for (module, _, _) in old.data_rules() {
        let name = module.kind.name().unwrap_or_default();
        let same = new
            .modules
            .iter_mut()
            .find(|m| m.kind.type_name() == module.kind.type_name() && m.kind.name() == module.kind.name());
        match (same.map(|m| &mut m.kind), &module.kind) {
            (Some(ModuleKind::Database(to)), ModuleKind::Database(from)) => to.rules = from.rules.clone(),
            (Some(ModuleKind::Api(to)), ModuleKind::Api(from)) => to.exclude_fields.clone_from(&from.exclude_fields),
            _ => {
                return Err(format!(
                    "The module “{name}” can only be removed or renamed by the user in Connections"
                ));
            }
        }
    }
    Ok(())
}

/// Keys of the user's own rules and of the confirmed structure of a database: `<connection>/<module>`. Not the source
/// id – that is the bare connection for its first database and moves when a module is added before it.
pub fn key(connection: &str, module: &str) -> String {
    format!("{connection}/{module}")
}

/// Database modules whose key changes with a new connections file (renamed connection or module): old → new.
pub fn renamed_keys(old: &ConnectionsFile, new: &ConnectionsFile) -> Vec<(String, String)> {
    let mut list = Vec::new();
    for before in &old.connections {
        let Some(after) = new.connections.iter().find(|c| !c.id.is_empty() && c.id == before.id) else {
            continue;
        };
        for m in &before.modules {
            let (ModuleKind::Database(d), Some(now)) = (&m.kind, counterpart(m, &after.modules)) else {
                continue;
            };
            let (from, to) = (
                key(before.name(), &d.name),
                key(after.name(), now.kind.name().unwrap_or_default()),
            );
            if from != to {
                list.push((from, to));
            }
        }
    }
    list
}

/// What `new` lets AI assistants read that `old` did not (import review, proposals, restored versions): entries that
/// are gone, per module. A removed module opens nothing.
pub fn loosened(old: &Connection, new: &Connection) -> Vec<String> {
    let mut list = Vec::new();
    for (module, before, waits) in old.data_rules() {
        let Some(now) = counterpart(module, &new.modules) else {
            continue;
        };
        let (after, still_waits): (&[String], bool) = match &now.kind {
            ModuleKind::Database(d) => (&d.rules.exclude, d.rules.review_new),
            ModuleKind::Api(a) => (&a.exclude_fields, false),
            _ => (&[], false),
        };
        let name = now.kind.name().unwrap_or_default();
        for rule in before.iter().filter(|r| !after.contains(r)) {
            list.push(format!(
                "AI assistants can read more: “{name}” no longer excludes {rule}"
            ));
        }
        if waits && !still_waits {
            list.push(format!(
                "AI assistants can read more: new tables and columns of “{name}” no longer wait for a review"
            ));
        }
    }
    list
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    #[test]
    fn grammar() {
        for good in [
            "shop.customers",
            "shop.customers.email",
            "*.*.email",
            "shop.*",
            "*.log",
            "*.users.phone",
            "a b.c",
        ] {
            assert_eq!(DataRule::parse(good).unwrap().text(), good);
        }
        for bad in [
            "",
            "customers",
            "a.b.c.d",
            "*.*",
            "*.*.*",
            "shop.customers.*",
            "shop.cust*",
            "shop..email",
            "a.b\n",
            "a.`b`",
            "a. b",
            "a.b;c",
        ] {
            // a trailing line break is trimmed like any YAML value
            assert_eq!(DataRule::parse(bad).is_err(), bad != "a.b\n", "{bad:?}");
        }
    }

    #[test]
    fn index_rules() {
        let r = |t: &str| DataRule::parse_for(t, DatabaseEngine::Elasticsearch).unwrap();
        assert!(
            r("logs-*").matches_table("indices", "Logs-2026.12.27") && !r("logs-*").matches_table("indices", "log")
        );
        assert!(!r("customers->email").matches_table("indices", "customers"));
        assert!(r("*->Email").matches_column("indices", "a.b", "contact.EMAIL.keyword"));
        assert!(r("cust*->contact.email").matches_column("indices", "customers", "a.contact.email"));
        assert!(!r("cust*->contact.email").matches_column("indices", "customers", "email"));
        assert!(!r("customers->email").matches_column("indices", "orders", "email"));
        assert!(!r("customers->mail").matches_column("indices", "customers", "email"));
        assert!(!r("*->email").names_table() && r("a->email").names_table());
        for bad in [
            "", "*", "**", "a b", "a->", "->b", "a->b*", "a->b..c", "a,b", "x:a", "a/b", "a\u{7}",
        ] {
            assert!(
                DataRule::parse_for(bad, DatabaseEngine::Elasticsearch).is_err(),
                "{bad:?}"
            );
        }
    }

    #[test]
    fn matching() {
        let r = |t: &str| DataRule::parse(t).unwrap();
        assert!(r("*.*.Email").matches_column("shop", "customers", "EMAIL"));
        assert!(!r("*.*.email").matches_table("shop", "customers"));
        assert!(r("shop.*").matches_table("Shop", "x"));
        assert!(!r("shop.customers").matches_column("shop", "customers", "email"));
        assert!(!r("shop.customers.email").matches_column("crm", "customers", "email"));
    }

    #[test]
    fn keys() {
        let r = |t: &str| KeyRule::parse(t).unwrap();
        assert!(r("session:*").matches_key("Session:1") && !r("session:*").matches_key("sess:1"));
        assert!(r("user:*:token").matches_key("user:1:2:token") && !r("user:*:token").matches_key("user:1:name"));
        assert!(r("*a*b?").matches_key("xaaybz") && !r("*a*b?").matches_key("xaayb"));
        assert_eq!(r("user:*->Password").field(), Some("password"));
        assert!(r("sess*").covers_group("session:*") && r("session:*").covers_group("session:*"));
        assert!(!r("session:?").covers_group("session:*") && !r("session:1*").covers_group("session:*"));
        assert!(!r("session:*").covers_group("*") && r("a?b:*").covers_group("a\\*b:*"));
        for bad in [
            "",
            "*",
            "**",
            "a[b]",
            "a\\b",
            "->x",
            "user:*->",
            "user:*->p*",
            "a\u{7}b",
        ] {
            assert!(KeyRule::parse(bad).is_err(), "{bad:?}");
        }
        // a pattern made to be slow stays fast
        let slow = format!("{}b", "*a".repeat(100));
        assert!(!r(&slow).matches_key(&"a".repeat(5000)));
    }

    #[test]
    fn nested_columns() {
        let r = |t: &str| DataRule::parse(t).unwrap();
        assert!(r("*.*.contact").matches_column("shop", "c", "contact.email"));
        assert!(r("*.*.email").matches_column("shop", "c", "contact.Email"));
        assert!(!r("*.*.mail").matches_column("shop", "c", "contact.email"));
        assert!(
            r("shop.fs.files").matches_table("shop", "fs.files") && !r("*.*.files").matches_table("shop", "fs.files")
        );
        assert!(
            !r("shop.fs.files").matches_table("shop", "fs") && r("shop.fs.files").column_in("shop", "fs").is_some()
        );
    }

    #[test]
    fn fields() {
        let r = |t: &str| FieldRule::parse(t).unwrap();
        let p = |t: &str| t.split('.').map(str::to_owned).collect::<Vec<_>>();
        assert!(r("iban").matches(&p("customer.bank.IBAN")));
        assert!(r("bank.iban").matches(&p("customer.bank.iban")));
        assert!(!r("bank.iban").matches(&p("iban")));
        assert!(r("invoices[].total").matches(&p("invoices.total")));
        assert!(FieldRule::parse("a..b").is_err() && FieldRule::parse("").is_err() && FieldRule::parse("*").is_err());
        for name in [
            "iban",
            "filter[iban]",
            "customer.iban",
            "iban__startswith",
            "IBAN",
            "iban[gte]",
        ] {
            assert!(r("iban").names(name), "{name}");
        }
        assert!(!r("name").names("username") && !r("name").names("sort"));
    }
}
