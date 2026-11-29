//! SELECT statements for one table (`TableRef`, `SortKey`, `TableQuery`) and the
//! string building of the Data grid (quick filters, "Open in Query" with selected rows, binary
//! columns, the row limit field). Everything still goes through `read_only::check` and the read-only transaction.

use std::fmt::Write as _;

use std::collections::BTreeSet;

use molecp_core::models::DatabaseEngine;

use crate::binary;
use crate::kind::ColumnKind;
use crate::quote;
use crate::read_only::{self, Rejection};
use crate::text::trim_ws_nl;

/// A table as the catalog names it, split for the engine: MySQL `schema` = database; PostgreSQL catalog schemas are
/// "database.schema" – the database is a connection parameter, the schema part of the SQL.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct TableRef {
    pub engine: DatabaseEngine,
    /// PostgreSQL: database to connect to; MySQL: `None`
    pub database: Option<String>,
    pub schema: String,
    pub table: String,
}

impl TableRef {
    pub fn new(engine: DatabaseEngine, catalog_schema: &str, table: &str) -> Self {
        let (database, schema) = match (engine, catalog_schema.split_once('.')) {
            (DatabaseEngine::Postgresql, Some((database, schema))) => (Some(database.to_owned()), schema.to_owned()),
            _ => (None, catalog_schema.to_owned()),
        };
        Self {
            engine,
            database,
            schema,
            table: table.to_owned(),
        }
    }

    /// A table named like the catalog does (MCP `browse_table`): MySQL `schema.table`, PostgreSQL
    /// `database.schema.table` or `schema.table` (database `None` – the caller fills in the connection's). `None` =
    /// no schema part or an empty piece. The table is the part after the last dot.
    pub fn from_name(engine: DatabaseEngine, name: &str) -> Option<Self> {
        let (schema, table) = trim_ws_nl(name).rsplit_once('.')?;
        let reference = Self::new(engine, schema, table);
        let empty = reference.schema.is_empty()
            || reference.table.is_empty()
            || reference.database.as_deref().is_some_and(str::is_empty);
        (!empty).then_some(reference)
    }

    pub fn qualified(&self) -> String {
        format!(
            "{}.{}",
            quote::identifier(&self.schema, self.engine),
            quote::identifier(&self.table, self.engine)
        )
    }

    /// Database the client connects to: PostgreSQL the catalog database, MySQL the table's schema – unqualified names
    /// in a filter (subqueries like `id IN (SELECT … FROM other)`) resolve there, like `USE` in HeidiSQL.
    pub fn connection_database(&self) -> &str {
        self.database.as_deref().unwrap_or(&self.schema)
    }
}

/// One column of an ORDER BY.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct SortKey {
    pub column: String,
    pub descending: bool,
}

impl SortKey {
    pub fn asc(column: &str) -> Self {
        Self {
            column: column.to_owned(),
            descending: false,
        }
    }

    pub fn desc(column: &str) -> Self {
        Self {
            column: column.to_owned(),
            descending: true,
        }
    }
}

/// SELECT of one table with filter (raw WHERE text, like HeidiSQL), order (several columns), limit and offset.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TableQuery {
    pub table: TableRef,
    pub filter: String,
    pub order: Vec<SortKey>,
    pub limit: i64,
    pub offset: i64,
    /// Explicit column list (hidden columns left out) – `None` = `*`
    pub columns: Option<Vec<String>>,
    /// Binary columns (MySQL): selected as `HEX(col) AS col` – the client would print the raw bytes as broken text
    pub binary: BTreeSet<String>,
    /// All columns in table order – needed to list them when binary columns are present and `columns` is `None`
    pub all_columns: Vec<String>,
}

impl TableQuery {
    pub const DEFAULT_LIMIT: i64 = 100;
    pub const MAX_LIMIT: i64 = 100_000;

    pub fn new(table: TableRef) -> Self {
        Self {
            table,
            filter: String::new(),
            order: Vec::new(),
            limit: Self::DEFAULT_LIMIT,
            offset: 0,
            columns: None,
            binary: BTreeSet::new(),
            all_columns: Vec::new(),
        }
    }

    fn engine(&self) -> DatabaseEngine {
        self.table.engine
    }

    fn where_text(&self) -> &str {
        trim_ws_nl(&self.filter)
    }

    fn where_clause(&self) -> String {
        let text = self.where_text();
        if text.is_empty() {
            String::new()
        } else {
            format!(" WHERE {text}")
        }
    }

    fn column_list(&self) -> String {
        let empty = BTreeSet::new();
        let hex = if self.engine() == DatabaseEngine::Mysql {
            &self.binary
        } else {
            &empty
        };
        let list = match &self.columns {
            Some(columns) => Some(columns),
            None if !hex.is_empty() => Some(&self.all_columns),
            None => None,
        };
        let Some(list) = list.filter(|l| !l.is_empty()) else {
            return "*".to_owned();
        };
        list.iter()
            .map(|column| {
                let name = quote::identifier(column, self.engine());
                if hex.contains(column) {
                    format!("HEX({name}) AS {name}")
                } else {
                    name
                }
            })
            .collect::<Vec<_>>()
            .join(", ")
    }

    fn order_list(&self) -> String {
        self.order
            .iter()
            .map(|k| quote::identifier(&k.column, self.engine()) + if k.descending { " DESC" } else { "" })
            .collect::<Vec<_>>()
            .join(", ")
    }

    fn clamped_limit(&self) -> i64 {
        self.limit.clamp(1, Self::MAX_LIMIT)
    }

    pub fn select(&self) -> String {
        let mut sql = format!(
            "SELECT {} FROM {}{}",
            self.column_list(),
            self.table.qualified(),
            self.where_clause()
        );
        if !self.order.is_empty() {
            let _ = write!(sql, " ORDER BY {}", self.order_list());
        }
        let _ = write!(sql, " LIMIT {}", self.clamped_limit());
        if self.offset > 0 {
            let _ = write!(sql, " OFFSET {}", self.offset);
        }
        sql
    }

    pub fn count(&self) -> String {
        format!("SELECT COUNT(*) FROM {}{}", self.table.qualified(), self.where_clause())
    }

    /// Export of all matching rows: filter and order, no LIMIT/OFFSET (the client's row cap still applies).
    pub fn unlimited(&self) -> String {
        let mut sql = format!(
            "SELECT {} FROM {}{}",
            self.column_list(),
            self.table.qualified(),
            self.where_clause()
        );
        if !self.order.is_empty() {
            let _ = write!(sql, " ORDER BY {}", self.order_list());
        }
        sql
    }

    /// The same query, readable – for "Open in Query".
    pub fn script(&self) -> String {
        let mut lines = vec![
            format!("SELECT {}", self.column_list()),
            format!("FROM {}", self.table.qualified()),
        ];
        let where_text = self.where_text();
        if !where_text.is_empty() {
            lines.push(format!("WHERE {where_text}"));
        }
        if !self.order.is_empty() {
            lines.push(format!("ORDER BY {}", self.order_list()));
        }
        let offset = if self.offset > 0 {
            format!(" OFFSET {}", self.offset)
        } else {
            String::new()
        };
        lines.push(format!("LIMIT {}{offset}", self.clamped_limit()));
        lines.join("\n") + ";"
    }

    /// Header click: plain = sort by this column only (ascending → descending → off); `additive` (⇧-click) = add it to
    /// the sort / switch it to descending / take it out, keeping the others.
    pub fn toggled(order: &[SortKey], column: &str, additive: bool) -> Vec<SortKey> {
        if additive {
            let mut order = order.to_vec();
            if let Some(index) = order.iter().position(|k| k.column == column) {
                if order[index].descending {
                    order.remove(index);
                } else {
                    order[index].descending = true;
                }
            } else {
                order.push(SortKey::asc(column));
            }
            return order;
        }
        if order == [SortKey::asc(column)] {
            return vec![SortKey::desc(column)];
        }
        if order == [SortKey::desc(column)] {
            return Vec::new();
        }
        vec![SortKey::asc(column)]
    }

    /// The statement as it is sent (single line, comments dropped) or why it is refused (`;`, write statements, …).
    pub fn checked(&self, sql: &str) -> Result<String, Rejection> {
        read_only::check(sql, self.engine())
    }

    /// `withBinary` of the Data tab: binary columns are read as HEX (MySQL) and need the full column list; a catalog
    /// without the columns gives a plain `SELECT *` (binary values then show as text).
    #[must_use]
    pub fn with_binary(mut self, binary: BTreeSet<String>, all_columns: Vec<String>) -> Self {
        self.binary = binary;
        self.all_columns = all_columns;
        if self.all_columns.is_empty() {
            self.binary.clear();
        }
        self
    }

    /// "Open in Query" with selected rows: adds `pk IN (…)` for the selected rows' primary key values (single-column
    /// primary key only – the caller checks that) and starts at the first row. `values`: the key column of the
    /// selected rows (NULLs and values that cannot be quoted are left out); `binary`: the key column is binary (shown
    /// as UUID / 0x… – back to a hex literal).
    #[must_use]
    pub fn selecting_rows(mut self, key_column: &str, values: &[Option<String>], binary: bool) -> Self {
        let literals: Vec<String> = values
            .iter()
            .flatten()
            .filter_map(|v| if binary { binary::literal(v) } else { quote::value(v) })
            .collect();
        if !literals.is_empty() {
            let condition = format!(
                "{} IN ({})",
                quote::identifier(key_column, self.engine()),
                literals.join(", ")
            );
            self.filter = if self.filter.is_empty() {
                condition
            } else {
                format!("({}) AND {condition}", self.filter)
            };
            self.offset = 0;
        }
        self
    }
}

/// Binary columns (blob, binary, varbinary, bytea) of the shown table – read as HEX, shown as UUID / 0x…
pub fn binary_columns<'a>(column_types: impl IntoIterator<Item = (&'a str, &'a str)>) -> BTreeSet<String> {
    column_types
        .into_iter()
        .filter(|(_, ty)| ColumnKind::of_type(ty) == Some(ColumnKind::Binary))
        .map(|(name, _)| name.to_owned())
        .collect()
}

/// Sort order as text (MCP `browse_table`): `created_at DESC, id` – columns separated by commas, each optionally
/// followed by `ASC` / `DESC` (any case). A name may be quoted with backticks or double quotes; it is quoted again by
/// `quote::identifier` when the statement is built, so nothing here reaches the SQL unquoted.
pub fn parse_order(text: &str) -> Result<Vec<SortKey>, Rejection> {
    let text = trim_ws_nl(text);
    if text.is_empty() {
        return Ok(Vec::new());
    }
    let mut keys = Vec::new();
    for part in text.split(',') {
        let part = trim_ws_nl(part);
        let (column, descending) = match part.rsplit_once(char::is_whitespace) {
            Some((column, word)) if word.eq_ignore_ascii_case("desc") => (trim_ws_nl(column), true),
            Some((column, word)) if word.eq_ignore_ascii_case("asc") => (trim_ws_nl(column), false),
            _ => (part, false),
        };
        let column = ['`', '"']
            .iter()
            .find_map(|q| column.strip_prefix(*q).and_then(|c| c.strip_suffix(*q)))
            .unwrap_or(column);
        if column.is_empty() {
            return Err(Rejection::new(format!(
                "order: “{part}” names no column – write e.g. created_at DESC, id"
            )));
        }
        if column
            .chars()
            .any(|c| c.is_control() || matches!(c, '`' | '"' | '(' | ')' | ';'))
            || column.contains(' ')
        {
            return Err(Rejection::new(format!(
                "order: “{column}” is not a column name – only columns with ASC/DESC are allowed (no expressions)"
            )));
        }
        keys.push(SortKey {
            column: column.to_owned(),
            descending,
        });
    }
    Ok(keys)
}

/// Row limit field (Data tab / Query tab): a number in 1…`MAX_LIMIT`, anything else the default.
pub fn parse_limit(text: &str) -> i64 {
    molecp_core::text::trim_blank(text)
        .parse::<i64>()
        .unwrap_or(TableQuery::DEFAULT_LIMIT)
        .clamp(1, TableQuery::MAX_LIMIT)
}

/// Why a quick filter could not be built.
pub const QUICK_FILTER_REFUSED: &str = "This value cannot be used in a filter (backslash or control characters)";

/// Quick filter from cell values (grid context menu): `col = v`, `col IN (…)` for several distinct values,
/// `col IS NULL` for NULLs – several parts joined with OR in parentheses. `binary`: the column shows UUID / 0x… –
/// filter with the hex literal. Err = a value cannot be quoted (`QUICK_FILTER_REFUSED`).
pub fn quick_filter(
    column: &str,
    values: &[Option<String>],
    engine: DatabaseEngine,
    binary: bool,
) -> Result<String, &'static str> {
    let name = quote::identifier(column, engine);
    let non_null: Vec<&String> = values.iter().flatten().collect();
    let literals: Vec<String> = non_null
        .iter()
        .filter_map(|v| if binary { binary::literal(v) } else { quote::value(v) })
        .collect();
    if literals.len() != non_null.len() {
        return Err(QUICK_FILTER_REFUSED);
    }
    let mut parts: Vec<String> = Vec::new();
    let mut unique: Vec<&String> = Vec::new();
    for literal in &literals {
        if !unique.contains(&literal) {
            unique.push(literal);
        }
    }
    if unique.len() == 1 {
        parts.push(format!("{name} = {}", unique[0]));
    }
    if unique.len() > 1 {
        let list: Vec<&str> = unique.iter().map(|s| s.as_str()).collect();
        parts.push(format!("{name} IN ({})", list.join(", ")));
    }
    if values.iter().any(Option::is_none) {
        parts.push(format!("{name} IS NULL"));
    }
    Ok(if parts.len() > 1 {
        format!("({})", parts.join(" OR "))
    } else {
        parts.concat()
    })
}

/// The filter after a quick filter was added: `current AND condition` (or the condition alone).
pub fn appended_filter(current: &str, condition: &str) -> String {
    let current = trim_ws_nl(current);
    if current.is_empty() {
        condition.to_owned()
    } else {
        format!("{current} AND {condition}")
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn quick_filters() {
        let e = DatabaseEngine::Mysql;
        assert_eq!(
            quick_filter("id", &[Some("5".into())], e, false).as_deref(),
            Ok("`id` = 5")
        );
        assert_eq!(
            quick_filter("n", &[Some("a".into()), Some("b".into()), Some("a".into())], e, false).as_deref(),
            Ok("`n` IN ('a', 'b')")
        );
        assert_eq!(quick_filter("n", &[None], e, false).as_deref(), Ok("`n` IS NULL"));
        assert_eq!(
            quick_filter("n", &[Some("x".into()), None], DatabaseEngine::Postgresql, false).as_deref(),
            Ok("(\"n\" = 'x' OR \"n\" IS NULL)")
        );
        assert_eq!(
            quick_filter("n", &[Some("a\\b".into())], e, false),
            Err(QUICK_FILTER_REFUSED)
        );
        assert_eq!(
            quick_filter("u", &[Some("0x0a0b".into())], e, true).as_deref(),
            Ok("`u` = 0x0a0b")
        );
        assert_eq!(appended_filter("  a > 1 ", "`b` = 2"), "a > 1 AND `b` = 2");
    }

    #[test]
    fn names_and_order_for_mcp() {
        let my = TableRef::from_name(DatabaseEngine::Mysql, " shop.orders ").unwrap();
        assert_eq!(
            (my.schema.as_str(), my.table.as_str(), my.database),
            ("shop", "orders", None)
        );
        let pg = TableRef::from_name(DatabaseEngine::Postgresql, "webstats.tracking.sessions").unwrap();
        assert_eq!(pg.database.as_deref(), Some("webstats"));
        assert_eq!((pg.schema.as_str(), pg.table.as_str()), ("tracking", "sessions"));
        let short = TableRef::from_name(DatabaseEngine::Postgresql, "tracking.sessions").unwrap();
        assert_eq!((short.database, short.schema.as_str()), (None, "tracking"));
        assert!(TableRef::from_name(DatabaseEngine::Mysql, "orders").is_none());
        assert!(TableRef::from_name(DatabaseEngine::Mysql, "shop.").is_none());
        assert!(TableRef::from_name(DatabaseEngine::Postgresql, ".x.t").is_none());
        assert_eq!(
            parse_order("created_at DESC, `id`, name asc").unwrap(),
            vec![SortKey::desc("created_at"), SortKey::asc("id"), SortKey::asc("name")]
        );
        assert_eq!(parse_order("  ").unwrap(), vec![]);
        assert!(parse_order("id, ").is_err());
        assert!(parse_order("RAND()").is_err());
        assert!(parse_order("a; DROP TABLE x").is_err());
        assert!(parse_order("a b DESC").is_err());
    }

    #[test]
    fn open_rows_in_query() {
        let r = TableRef::new(DatabaseEngine::Mysql, "shop", "orders");
        let mut q = TableQuery::new(r);
        q.filter = "a > 1".into();
        q.offset = 200;
        let q = q.selecting_rows("id", &[Some("3".into()), None, Some("O'K".into())], false);
        assert_eq!(
            q.script(),
            "SELECT *\nFROM `shop`.`orders`\nWHERE (a > 1) AND `id` IN (3, 'O''K')\nLIMIT 100;"
        );
        assert_eq!(parse_limit(" 50 "), 50);
        assert_eq!(parse_limit("x"), 100);
        assert_eq!(parse_limit("0"), 1);
        assert_eq!(parse_limit("9999999"), 100_000);
    }
}
