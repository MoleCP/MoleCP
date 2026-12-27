//! Columns, keys (indexes) and foreign keys of one table, read live (`TableStructure`).

use std::collections::{BTreeMap, HashSet};

use molecp_core::models::DatabaseEngine;
use molecp_core::text::trim_blank;

use crate::overview::{POSTGRES_DEFAULT_COLLATION, TableInfo};
use crate::quote;
use crate::table::TableRef;
use crate::tabular::TabularResult;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Column {
    pub name: String,
    pub type_name: String,
    pub nullable: bool,
    pub default_value: Option<String>,
    pub extra: String,
    pub comment: String,
    /// PRI / UNI / MUL – from the indexes
    pub key: String,
    /// Text columns only (MySQL `COLLATION_NAME`, PostgreSQL `collname` – "default" = the database's)
    pub collation: Option<String>,
}

impl Column {
    pub fn new(name: &str, type_name: &str, nullable: bool, comment: &str) -> Self {
        Self {
            name: name.to_owned(),
            type_name: type_name.to_owned(),
            nullable,
            default_value: None,
            extra: String::new(),
            comment: comment.to_owned(),
            key: String::new(),
            collation: None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Key {
    pub name: String,
    /// PRIMARY / UNIQUE / INDEX
    pub kind: String,
    pub columns: Vec<String>,
    pub index_type: String,
}

impl Key {
    pub fn new(name: &str, kind: &str, columns: &[&str], index_type: &str) -> Self {
        Self {
            name: name.to_owned(),
            kind: kind.to_owned(),
            columns: columns.iter().map(|c| (*c).to_owned()).collect(),
            index_type: index_type.to_owned(),
        }
    }

    /// PRIMARY / UNIQUE / FULLTEXT / SPATIAL / INDEX (MySQL reports FULLTEXT and SPATIAL as index type)
    pub fn display_kind(&self) -> &str {
        if self.kind != "INDEX" {
            return &self.kind;
        }
        match self.index_type.to_uppercase().as_str() {
            "FULLTEXT" => "FULLTEXT",
            "SPATIAL" => "SPATIAL",
            _ => &self.kind,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ForeignKey {
    pub name: String,
    pub columns: Vec<String>,
    pub referenced_table: String,
    pub referenced_columns: Vec<String>,
}

/// Index information per column for the grid header.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
#[allow(clippy::struct_excessive_bools)] // independent marks of one column
pub struct ColumnMarks {
    pub primary: bool,
    pub unique: bool,
    /// First column of a (non-unique) index – the index can be used for this column alone
    pub indexed: bool,
    /// Later column of a multi-column index only
    pub in_index: bool,
    /// Part of a FULLTEXT index (MySQL)
    pub fulltext: bool,
    /// Part of a SPATIAL index (MySQL)
    pub spatial: bool,
    /// "→ schema.table (column)"
    pub foreign_key: Option<String>,
    /// Tooltip lines ("Primary key", "Index `idx_a` (column 1 of 2)", …)
    pub notes: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct TableStructure {
    pub columns: Vec<Column>,
    pub keys: Vec<Key>,
    pub foreign_keys: Vec<ForeignKey>,
    /// Engine, sizes, collation, times of the table (`None`: not readable; boxed – structures travel in enums)
    pub table: Option<Box<TableInfo>>,
    /// Collation a column is compared with: the table's (MySQL) / "default" (PostgreSQL); `None` = unknown
    pub default_collation: Option<String>,
}

impl TableStructure {
    /// Columns whose name, type or comment contains `search` (case-insensitive), with the keys / foreign keys that use
    /// one of them or whose name matches.
    #[must_use]
    pub fn filtered(&self, search: &str) -> Self {
        let query = trim_blank(search).to_lowercase();
        if query.is_empty() {
            return self.clone();
        }
        let hits: Vec<Column> = self
            .columns
            .iter()
            .filter(|c| {
                [&c.name, &c.type_name, &c.comment]
                    .iter()
                    .any(|v| v.to_lowercase().contains(&query))
                    || c.collation.as_ref().is_some_and(|v| v.to_lowercase().contains(&query))
            })
            .cloned()
            .collect();
        let names: HashSet<&str> = hits.iter().map(|c| c.name.as_str()).collect();
        let uses = |name: &str, columns: &[String]| {
            name.to_lowercase().contains(&query) || columns.iter().any(|c| names.contains(c.as_str()))
        };
        Self {
            table: self.table.clone(),
            default_collation: self.default_collation.clone(),
            keys: self
                .keys
                .iter()
                .filter(|k| uses(&k.name, &k.columns))
                .cloned()
                .collect(),
            foreign_keys: self
                .foreign_keys
                .iter()
                .filter(|f| uses(&f.name, &f.columns))
                .cloned()
                .collect(),
            columns: hits,
        }
    }

    /// Adds the table metadata; the default collation columns are compared with is the table's (MySQL) or the
    /// database's, named "default" on a column (PostgreSQL).
    #[must_use]
    pub fn with_table(mut self, table: Option<TableInfo>, engine: DatabaseEngine) -> Self {
        self.default_collation = match engine {
            DatabaseEngine::Mysql | DatabaseEngine::Mariadb => table.as_ref().and_then(|t| t.collation.clone()),
            DatabaseEngine::Postgresql => Some(POSTGRES_DEFAULT_COLLATION.to_owned()),
            DatabaseEngine::Clickhouse
            | DatabaseEngine::Sqlite
            | DatabaseEngine::Mongodb
            | DatabaseEngine::Redis
            | DatabaseEngine::Elasticsearch => None,
        };
        self.table = table.map(Box::new);
        self
    }

    /// The column's collation is not the table's default – comparing/joining it with columns of the default (or
    /// another) collation needs `COLLATE` on MySQL ("Illegal mix of collations") and may not use an index.
    pub fn collation_differs(&self, column: &Column) -> bool {
        match (&column.collation, &self.default_collation) {
            (Some(own), Some(default)) => own != default,
            _ => false,
        }
    }

    /// Marks of every column that is part of a key or foreign key.
    pub fn column_marks(&self) -> BTreeMap<String, ColumnMarks> {
        let mut marks: BTreeMap<String, ColumnMarks> = BTreeMap::new();
        for key in &self.keys {
            let count = key.columns.len();
            for (position, column) in key.columns.iter().enumerate() {
                let mark = marks.entry(column.clone()).or_default();
                let part = if count > 1 {
                    format!(" (column {} of {count})", position + 1)
                } else {
                    String::new()
                };
                match key.kind.as_str() {
                    "PRIMARY" => {
                        mark.primary = true;
                        mark.notes.push(format!("Primary key{part}"));
                    }
                    "UNIQUE" => {
                        if position == 0 {
                            mark.unique = true;
                        } else {
                            mark.in_index = true;
                        }
                        mark.notes.push(format!("Unique index {}{part}", key.name));
                    }
                    _ => match key.display_kind() {
                        "FULLTEXT" => {
                            mark.fulltext = true;
                            mark.notes.push(format!("Fulltext index {}{part}", key.name));
                        }
                        "SPATIAL" => {
                            mark.spatial = true;
                            mark.notes.push(format!("Spatial index {}{part}", key.name));
                        }
                        _ => {
                            if position == 0 {
                                mark.indexed = true;
                            } else {
                                mark.in_index = true;
                            }
                            mark.notes.push(format!("Index {}{part}", key.name));
                        }
                    },
                }
            }
        }
        for fk in &self.foreign_keys {
            for (column, target) in fk.columns.iter().zip(&fk.referenced_columns) {
                let mark = marks.entry(column.clone()).or_default();
                mark.foreign_key = Some(format!("{} ({target})", fk.referenced_table));
                mark.notes
                    .push(format!("Foreign key {} → {} ({target})", fk.name, fk.referenced_table));
            }
        }
        marks
    }

    /// Keys and foreign keys as text for an AI assistant (MCP `describe_table`, read live – the catalog stores
    /// columns only): one line each, `PRIMARY KEY (id)`, `UNIQUE uq_email (email)`, `INDEX idx_a (a, b)`,
    /// `fk_c (customer_id) → shop.customers (id)`.
    pub fn keys_text(&self) -> String {
        let mut lines = vec!["Keys:".to_owned()];
        if self.keys.is_empty() {
            lines.push("none".to_owned());
        }
        for key in &self.keys {
            let columns = key.columns.join(", ");
            lines.push(match key.display_kind() {
                "PRIMARY" => format!("PRIMARY KEY ({columns})"),
                kind => format!("{kind} {} ({columns})", key.name),
            });
        }
        lines.push("Foreign keys:".to_owned());
        if self.foreign_keys.is_empty() {
            lines.push("none".to_owned());
        }
        for fk in &self.foreign_keys {
            lines.push(format!(
                "{} ({}) → {} ({})",
                fk.name,
                fk.columns.join(", "),
                fk.referenced_table,
                fk.referenced_columns.join(", ")
            ));
        }
        lines.join("\n")
    }

    // Queries (name values come from the catalog – quoted as literals)

    pub fn columns_query(table: &TableRef) -> Option<String> {
        let schema = quote::literal(&table.schema)?;
        let name = quote::literal(&table.table)?;
        Some(match table.engine {
            // ADR 0054: MongoDB / Redis read their structure without SQL (`molecp_data` builds it)
            DatabaseEngine::Mongodb | DatabaseEngine::Redis | DatabaseEngine::Elasticsearch => return None,
            DatabaseEngine::Mysql | DatabaseEngine::Mariadb => format!(
                "SELECT COLUMN_NAME, COLUMN_TYPE, IS_NULLABLE, COLUMN_DEFAULT, EXTRA, COLUMN_COMMENT, COLLATION_NAME \
                 FROM information_schema.COLUMNS \
                 WHERE TABLE_SCHEMA = {schema} AND TABLE_NAME = {name} ORDER BY ORDINAL_POSITION"
            ),
            DatabaseEngine::Postgresql => format!(
                "SELECT a.attname, format_type(a.atttypid, a.atttypmod), CASE WHEN a.attnotnull THEN 'NO' ELSE 'YES' END, \
                 pg_get_expr(d.adbin, d.adrelid), CASE WHEN a.attidentity <> '' THEN 'identity' ELSE '' END, \
                 regexp_replace(coalesce(col_description(c.oid, a.attnum), ''), '[\\t\\r\\n]+', ' ', 'g'), co.collname \
                 FROM pg_attribute a JOIN pg_class c ON c.oid = a.attrelid JOIN pg_namespace n ON n.oid = c.relnamespace \
                 LEFT JOIN pg_attrdef d ON d.adrelid = a.attrelid AND d.adnum = a.attnum \
                 LEFT JOIN pg_collation co ON co.oid = a.attcollation AND a.attcollation <> 0 \
                 WHERE n.nspname = {schema} AND c.relname = {name} AND a.attnum > 0 AND NOT a.attisdropped ORDER BY a.attnum"
            ),
            DatabaseEngine::Clickhouse => format!(
                "SELECT name, type, if(type LIKE 'Nullable(%', 'YES', 'NO'), default_expression, default_kind, \
                 replaceRegexpAll(comment, '[\\t\\r\\n]+', ' '), NULL FROM system.columns \
                 WHERE database = {schema} AND table = {name} ORDER BY position"
            ),
            // ADR 0052: one file = schema `main`; the table-valued pragmas only read
            DatabaseEngine::Sqlite => format!(
                "SELECT name, type, CASE WHEN \"notnull\" THEN 'NO' ELSE 'YES' END, dflt_value, \
                 CASE WHEN pk > 0 THEN 'primary key' ELSE '' END, '', NULL FROM pragma_table_info({name}) ORDER BY cid"
            ),
        })
    }

    /// Rows: index name, PRIMARY/UNIQUE/INDEX, column, index type – one row per column, in index order.
    pub fn keys_query(table: &TableRef) -> Option<String> {
        let schema = quote::literal(&table.schema)?;
        let name = quote::literal(&table.table)?;
        Some(match table.engine {
            // ADR 0054: MongoDB / Redis read their structure without SQL (`molecp_data` builds it)
            DatabaseEngine::Mongodb | DatabaseEngine::Redis | DatabaseEngine::Elasticsearch => return None,
            DatabaseEngine::Mysql | DatabaseEngine::Mariadb => format!(
                "SELECT INDEX_NAME, CASE WHEN INDEX_NAME = 'PRIMARY' THEN 'PRIMARY' WHEN NON_UNIQUE = 0 THEN 'UNIQUE' ELSE 'INDEX' END, \
                 COLUMN_NAME, INDEX_TYPE FROM information_schema.STATISTICS WHERE TABLE_SCHEMA = {schema} AND TABLE_NAME = {name} \
                 ORDER BY INDEX_NAME = 'PRIMARY' DESC, INDEX_NAME, SEQ_IN_INDEX"
            ),
            DatabaseEngine::Postgresql => format!(
                "SELECT i.relname, CASE WHEN ix.indisprimary THEN 'PRIMARY' WHEN ix.indisunique THEN 'UNIQUE' ELSE 'INDEX' END, \
                 coalesce(a.attname, '(expression)'), am.amname FROM pg_index ix JOIN pg_class t ON t.oid = ix.indrelid \
                 JOIN pg_class i ON i.oid = ix.indexrelid JOIN pg_namespace n ON n.oid = t.relnamespace JOIN pg_am am ON am.oid = i.relam \
                 JOIN LATERAL unnest(ix.indkey) WITH ORDINALITY AS k(attnum, ord) ON true \
                 LEFT JOIN pg_attribute a ON a.attrelid = t.oid AND a.attnum = k.attnum \
                 WHERE n.nspname = {schema} AND t.relname = {name} ORDER BY ix.indisprimary DESC, i.relname, k.ord"
            ),
            // the primary key is the sorting key's prefix – the only "index" a MergeTree table has
            DatabaseEngine::Clickhouse => format!(
                "SELECT 'PRIMARY', 'PRIMARY', name, 'sorting key' FROM system.columns \
                 WHERE database = {schema} AND table = {name} AND is_in_primary_key ORDER BY position"
            ),
            DatabaseEngine::Sqlite => format!(
                "SELECT 'PRIMARY', 'PRIMARY', name, '' FROM pragma_table_info({name}) WHERE pk > 0 \
                 UNION ALL SELECT il.name, CASE WHEN il.\"unique\" THEN 'UNIQUE' ELSE 'INDEX' END, ii.name, '' \
                 FROM pragma_index_list({name}) il JOIN pragma_index_info(il.name) ii WHERE il.origin <> 'pk'"
            ),
        })
    }

    /// Rows: constraint, column, referenced schema, referenced table, referenced column.
    pub fn foreign_keys_query(table: &TableRef) -> Option<String> {
        let schema = quote::literal(&table.schema)?;
        let name = quote::literal(&table.table)?;
        Some(match table.engine {
            // ADR 0054: MongoDB / Redis read their structure without SQL (`molecp_data` builds it)
            DatabaseEngine::Mongodb | DatabaseEngine::Redis | DatabaseEngine::Elasticsearch => return None,
            DatabaseEngine::Mysql | DatabaseEngine::Mariadb => format!(
                "SELECT CONSTRAINT_NAME, COLUMN_NAME, REFERENCED_TABLE_SCHEMA, REFERENCED_TABLE_NAME, REFERENCED_COLUMN_NAME \
                 FROM information_schema.KEY_COLUMN_USAGE WHERE TABLE_SCHEMA = {schema} AND TABLE_NAME = {name} \
                 AND REFERENCED_TABLE_NAME IS NOT NULL ORDER BY CONSTRAINT_NAME, ORDINAL_POSITION"
            ),
            DatabaseEngine::Postgresql => format!(
                "SELECT con.conname, a.attname, rn.nspname, rc.relname, ra.attname FROM pg_constraint con \
                 JOIN pg_class c ON c.oid = con.conrelid JOIN pg_namespace n ON n.oid = c.relnamespace \
                 JOIN pg_class rc ON rc.oid = con.confrelid JOIN pg_namespace rn ON rn.oid = rc.relnamespace \
                 JOIN LATERAL unnest(con.conkey, con.confkey) WITH ORDINALITY AS k(col, refcol, ord) ON true \
                 JOIN pg_attribute a ON a.attrelid = con.conrelid AND a.attnum = k.col \
                 JOIN pg_attribute ra ON ra.attrelid = con.confrelid AND ra.attnum = k.refcol \
                 WHERE con.contype = 'f' AND n.nspname = {schema} AND c.relname = {name} ORDER BY con.conname, k.ord"
            ),
            // ClickHouse has no foreign keys
            DatabaseEngine::Clickhouse => "SELECT '', '', '', '', '' WHERE 1 = 0".to_owned(),
            DatabaseEngine::Sqlite => format!(
                "SELECT 'fk_' || id, \"from\", 'main', \"table\", \"to\" FROM pragma_foreign_key_list({name}) ORDER BY id, seq"
            ),
        })
    }

    /// Builds the structure from the three results (MySQL escaped / psql plain); the column result's 7th field
    /// (collation) is optional.
    pub fn parse_text(columns: &str, keys: &str, foreign_keys: &str, escaped: bool) -> Self {
        Self::parse(
            &TabularResult::parse(columns, escaped),
            &TabularResult::parse(keys, escaped),
            &TabularResult::parse(foreign_keys, escaped),
        )
    }

    pub fn parse(columns: &TabularResult, keys: &TabularResult, foreign_keys: &TabularResult) -> Self {
        let cell = |row: &[Option<String>], i: usize| row.get(i).cloned().flatten().unwrap_or_default();
        let mut key_list: Vec<Key> = Vec::new();
        for row in keys.rows.iter().filter(|r| r.len() >= 4) {
            let name = cell(row, 0);
            let column = cell(row, 2);
            if let Some(key) = key_list.iter_mut().find(|k| k.name == name) {
                key.columns.push(column);
            } else {
                let kind = row[1].clone().unwrap_or_else(|| "INDEX".to_owned());
                key_list.push(Key {
                    name,
                    kind,
                    columns: vec![column],
                    index_type: cell(row, 3),
                });
            }
        }
        let mut fk_list: Vec<ForeignKey> = Vec::new();
        for row in foreign_keys.rows.iter().filter(|r| r.len() >= 5) {
            let name = cell(row, 0);
            let target = format!("{}.{}", cell(row, 2), cell(row, 3));
            if let Some(fk) = fk_list.iter_mut().find(|f| f.name == name) {
                fk.columns.push(cell(row, 1));
                fk.referenced_columns.push(cell(row, 4));
            } else {
                fk_list.push(ForeignKey {
                    name,
                    columns: vec![cell(row, 1)],
                    referenced_table: target,
                    referenced_columns: vec![cell(row, 4)],
                });
            }
        }
        let column_list = columns
            .rows
            .iter()
            .filter(|r| r.len() >= 6)
            .map(|row| {
                let name = cell(row, 0);
                let first_is = |k: &Key| k.columns.first() == Some(&name);
                let key = if key_list
                    .iter()
                    .any(|k| k.kind == "PRIMARY" && k.columns.contains(&name))
                {
                    "PRI"
                } else if key_list.iter().any(|k| k.kind == "UNIQUE" && first_is(k)) {
                    "UNI"
                } else if key_list.iter().any(first_is) {
                    "MUL"
                } else {
                    ""
                };
                Column {
                    type_name: cell(row, 1),
                    nullable: row[2].as_deref() == Some("YES"),
                    default_value: row[3].clone(),
                    extra: cell(row, 4),
                    comment: cell(row, 5),
                    key: key.to_owned(),
                    collation: row.get(6).cloned().flatten().filter(|c| !c.is_empty()),
                    name,
                }
            })
            .collect();
        Self {
            columns: column_list,
            keys: key_list,
            foreign_keys: fk_list,
            table: None,
            default_collation: None,
        }
    }
}
