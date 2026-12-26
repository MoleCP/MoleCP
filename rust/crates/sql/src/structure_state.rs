//! Tables and columns of a database by name, and what changed since the user last confirmed them (ADR 0083). An
//! excluded column that is moved or renamed takes no rule with it: when one disappears, everything new waits.

use std::collections::BTreeMap;

use molecp_core::data_rule::DataRule;
use serde::{Deserialize, Serialize};

/// schema → table → column → type. Names only – never values.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Names(pub BTreeMap<String, BTreeMap<String, TableNames>>);

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct TableNames {
    pub columns: BTreeMap<String, String>,
    /// In a list of new items: the whole table is new.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub new: bool,
}

/// `schema.table` or `schema.table.column` with the column's type.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct Item {
    pub schema: String,
    pub table: String,
    pub column: Option<String>,
    #[serde(default)]
    pub kind: String,
}

impl Item {
    pub fn text(&self) -> String {
        match &self.column {
            Some(c) => format!("{}.{}.{c}", self.schema, self.table),
            None => format!("{}.{}", self.schema, self.table),
        }
    }
}

impl Names {
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub fn insert_table(&mut self, schema: &str, table: &str, columns: &[(String, String)]) {
        self.table_mut(schema, table).columns.extend(columns.iter().cloned());
    }

    fn table_mut(&mut self, schema: &str, table: &str) -> &mut TableNames {
        self.0
            .entry(schema.to_owned())
            .or_default()
            .entry(table.to_owned())
            .or_default()
    }

    fn get(&self, schema: &str, table: &str) -> Option<&TableNames> {
        self.0.get(schema)?.get(table)
    }

    pub fn table_is_new(&self, schema: &str, table: &str) -> bool {
        self.get(schema, table).is_some_and(|t| t.new)
    }

    pub fn has_column(&self, schema: &str, table: &str, column: &str) -> bool {
        self.get(schema, table).is_some_and(|t| t.columns.contains_key(column))
    }

    fn tables(&self) -> impl Iterator<Item = (&String, &String, &TableNames)> {
        self.0
            .iter()
            .flat_map(|(s, tables)| tables.iter().map(move |(t, names)| (s, t, names)))
    }

    /// Everything that is here and not in `known`.
    #[must_use]
    pub fn since(&self, known: &Self) -> Self {
        let mut new = Self::default();
        for (schema, table, names) in self.tables() {
            let before = known.get(schema, table);
            let columns: BTreeMap<String, String> = names
                .columns
                .iter()
                .filter(|(c, _)| before.is_none_or(|b| !b.columns.contains_key(*c)))
                .map(|(c, t)| (c.clone(), t.clone()))
                .collect();
            if before.is_none() || !columns.is_empty() {
                *new.table_mut(schema, table) = TableNames {
                    columns,
                    new: before.is_none(),
                };
            }
        }
        new
    }

    /// Tables and columns the rules exclude here.
    fn excluded(&self, rules: &[DataRule]) -> Vec<Item> {
        let mut list = Vec::new();
        for (schema, table, names) in self.tables() {
            if rules.iter().any(|r| r.matches_table(schema, table)) {
                list.push(Item {
                    schema: schema.clone(),
                    table: table.clone(),
                    column: None,
                    kind: String::new(),
                });
                continue;
            }
            for (column, kind) in &names.columns {
                if rules.iter().any(|r| r.matches_column(schema, table, column)) {
                    list.push(Item {
                        schema: schema.clone(),
                        table: table.clone(),
                        column: Some(column.clone()),
                        kind: kind.clone(),
                    });
                }
            }
        }
        list
    }

    fn has(&self, item: &Item) -> bool {
        self.get(&item.schema, &item.table)
            .is_some_and(|t| item.column.as_ref().is_none_or(|c| t.columns.contains_key(c)))
    }

    /// Rules without anything to exclude here.
    pub fn unmatched<'r>(&self, rules: &'r [DataRule]) -> Vec<&'r DataRule> {
        rules.iter().filter(|r| self.matches(r) == 0).collect()
    }

    /// How many tables / columns a rule excludes ("Matches now").
    pub fn matches(&self, rule: &DataRule) -> usize {
        self.tables()
            .map(|(s, t, names)| {
                // both for a rule like `shop.fs.files`: a collection of that name, or the field of another one
                usize::from(rule.matches_table(s, t))
                    + names.columns.keys().filter(|c| rule.matches_column(s, t, c)).count()
            })
            .sum()
    }

    /// The items as a list – a new table with its columns, or alone when none are known (`MongoDB` collections).
    pub fn items(&self) -> Vec<Item> {
        self.tables()
            .flat_map(|(s, t, names)| {
                let alone = names.columns.is_empty().then(|| Item {
                    schema: s.clone(),
                    table: t.clone(),
                    column: None,
                    kind: "collection".to_owned(),
                });
                alone.into_iter().chain(names.columns.iter().map(move |(c, kind)| Item {
                    schema: s.clone(),
                    table: t.clone(),
                    column: Some(c.clone()),
                    kind: kind.clone(),
                }))
            })
            .collect()
    }
}

/// What a fresh look at the database means.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Change {
    /// Excluded tables / columns that are gone without a rule covering a new place of the same name.
    pub lost: Vec<Item>,
    /// New items no assistant reads until the user looked at them. Empty = nothing to ask, the structure is confirmed.
    pub waiting: Names,
}

/// Compares the confirmed structure with the current one. Per item, not per rule: `*.*.email` with two matches still
/// loses one when `customers.email` becomes `contacts.address`.
pub fn compare(confirmed: &Names, current: &Names, rules: &[DataRule], review_new: bool) -> Change {
    let new = current.since(confirmed);
    let excluded_new = new.excluded(rules);
    let lost: Vec<Item> = confirmed
        .excluded(rules)
        .into_iter()
        .filter(|old| {
            let lower = |v: &Option<String>| v.as_ref().map(|v| v.to_lowercase());
            let moved = excluded_new.iter().any(|n| match &old.column {
                Some(_) => lower(&n.column) == lower(&old.column),
                None => n.column.is_none() && n.table.to_lowercase() == old.table.to_lowercase(),
            });
            !current.has(old) && !moved
        })
        .collect();
    let wait = review_new || !lost.is_empty();
    Change {
        waiting: if wait {
            without_excluded(&new, rules)
        } else {
            Names::default()
        },
        lost,
    }
}

/// New items a rule already excludes need no decision.
fn without_excluded(new: &Names, rules: &[DataRule]) -> Names {
    let mut out = Names::default();
    for (schema, table, names) in new.tables() {
        if rules.iter().any(|r| r.matches_table(schema, table)) {
            continue;
        }
        let columns: BTreeMap<String, String> = names
            .columns
            .iter()
            .filter(|(c, _)| !rules.iter().any(|r| r.matches_column(schema, table, c)))
            .map(|(c, t)| (c.clone(), t.clone()))
            .collect();
        if names.new || !columns.is_empty() {
            *out.table_mut(schema, table) = TableNames {
                columns,
                new: names.new,
            };
        }
    }
    out
}

/// "phone" → "`phone_number`": a hint for the review, never a decision.
pub fn similar(lost: &Item, new: &Item) -> bool {
    let words = |v: &str| -> Vec<String> {
        v.to_lowercase()
            .split(|c: char| !c.is_alphanumeric())
            .filter(|w| w.chars().count() > 2 && *w != "the")
            .map(str::to_owned)
            .collect()
    };
    let (Some(a), Some(b)) = (&lost.column, &new.column) else {
        return words(&lost.table).iter().any(|w| words(&new.table).contains(w));
    };
    let (a, b) = (words(a), words(b));
    a.iter().any(|x| {
        b.iter()
            .any(|y| x == y || x.contains(y.as_str()) || y.contains(x.as_str()))
    })
}

/// Column names that usually hold personal data or secrets (suggestions in the Data Catalog – by name only).
pub fn looks_personal(column: &str) -> bool {
    const WORDS: [&str; 40] = [
        "email",
        "mail",
        "phone",
        "telephone",
        "mobile",
        "fax",
        "birthday",
        "birthdate",
        "dob",
        "birth",
        "iban",
        "bic",
        "swift",
        "ssn",
        "passport",
        "password",
        "passwd",
        "pwd",
        "secret",
        "token",
        "salt",
        "firstname",
        "lastname",
        "surname",
        "address",
        "street",
        "zip",
        "postcode",
        "taxid",
        "vat",
        "creditcard",
        "cvv",
        "cvc",
        "ip",
        "telefon",
        "strasse",
        "geburtsdatum",
        "vorname",
        "nachname",
        "kontonummer",
    ];
    // `billingEmail`, `billing_email`, `e_mail`, `first_name`
    let mut spaced = String::new();
    let mut lower_before = false;
    for c in column.chars() {
        if c.is_uppercase() && lower_before {
            spaced.push('_');
        }
        lower_before = c.is_lowercase() || c.is_numeric();
        spaced.extend(c.to_lowercase());
    }
    let parts: Vec<&str> = spaced
        .split(|c: char| !c.is_alphanumeric())
        .filter(|p| !p.is_empty())
        .collect();
    parts.iter().any(|p| WORDS.contains(p))
        || parts.windows(2).any(|w| WORDS.contains(&w.concat().as_str()))
        || WORDS.contains(&parts.concat().as_str())
}
