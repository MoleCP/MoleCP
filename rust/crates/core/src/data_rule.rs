//! Data rules for AI assistants (ADR 0083): the `exclude:` entries of a database module (`schema.table`,
//! `schema.table.column`, `*` for a whole part) and the `exclude-fields:` entries of an API module. Shared files come
//! from chat, so the grammar is checked when a file is read (`Connection::problem`); what a rule means for a statement
//! is `molecp_sql::data_rules`, for an API answer `molecp_api::fields` – both use these parsers.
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

    /// The engines the statement check knows. A rule on another engine is refused – never one that looks active and
    /// does nothing.
    pub fn supported(engine: DatabaseEngine) -> bool {
        matches!(
            engine,
            DatabaseEngine::Mysql | DatabaseEngine::Mariadb | DatabaseEngine::Postgresql
        )
    }

    pub fn problem(&self, engine: DatabaseEngine) -> Option<String> {
        if self.is_empty() {
            return None;
        }
        if !Self::supported(engine) {
            return Some(format!(
                "“exclude” / “new-columns” work only for MySQL, MariaDB and PostgreSQL, not for {}",
                engine.title()
            ));
        }
        if self.exclude.len() > MAX_RULES {
            return Some(format!("more than {MAX_RULES} “exclude” entries"));
        }
        self.exclude.iter().find_map(|r| DataRule::parse(r).err())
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
        let same = |rule: &Option<String>, name: &str| rule.as_ref().is_none_or(|r| *r == name.to_lowercase());
        same(&self.schema, schema) && same(&self.table, table)
    }

    /// Does the rule exclude the whole table?
    pub fn matches_table(&self, schema: &str, table: &str) -> bool {
        self.column.is_none() && self.covers(schema, table)
    }

    /// Does the rule exclude this column (a rule for the whole table does not count)?
    pub fn matches_column(&self, schema: &str, table: &str, column: &str) -> bool {
        self.column.as_ref().is_some_and(|c| *c == column.to_lowercase()) && self.covers(schema, table)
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
    fn matching() {
        let r = |t: &str| DataRule::parse(t).unwrap();
        assert!(r("*.*.Email").matches_column("shop", "customers", "EMAIL"));
        assert!(!r("*.*.email").matches_table("shop", "customers"));
        assert!(r("shop.*").matches_table("Shop", "x"));
        assert!(!r("shop.customers").matches_column("shop", "customers", "email"));
        assert!(!r("shop.customers.email").matches_column("crm", "customers", "email"));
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
