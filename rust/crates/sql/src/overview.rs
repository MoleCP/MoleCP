//! Schema overview of the Data tab: every table of one MySQL database / PostgreSQL schema with its metadata (engine,
//! row estimate, sizes, collation, times, comment) and the columns whose collation differs from their table's – mixed
//! collations make MySQL joins fail ("Illegal mix of collations") or skip indexes, so they are shown on purpose.
//! The same table query (with a table name) gives the header line of the Structure pane (`TableInfo`).

use molecp_core::models::DatabaseEngine;

use crate::quote;
use crate::tabular::TabularResult;

/// PostgreSQL's name of the database collation on a column (`pg_collation.collname` of oid 100).
pub const POSTGRES_DEFAULT_COLLATION: &str = "default";

/// Metadata of one table or view.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct TableInfo {
    pub name: String,
    /// BASE TABLE / VIEW / SYSTEM VIEW / MATERIALIZED VIEW / FOREIGN TABLE
    pub kind: String,
    pub view: bool,
    /// MySQL storage engine (`InnoDB`, `MyISAM`, …) / PostgreSQL access method (`heap`)
    pub engine: Option<String>,
    /// Estimate (MySQL `TABLE_ROWS`, PostgreSQL `reltuples`) – never counted
    pub rows: Option<i64>,
    pub data_bytes: Option<i64>,
    pub index_bytes: Option<i64>,
    /// MySQL `DATA_FREE`: allocated but unused
    pub free_bytes: Option<i64>,
    pub auto_increment: Option<i64>,
    /// Default collation of the table (MySQL only; PostgreSQL has none per table)
    pub collation: Option<String>,
    pub row_format: Option<String>,
    pub created: Option<String>,
    pub updated: Option<String>,
    pub comment: String,
}

/// A column whose collation differs from its table's default (PostgreSQL: from the database's).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ColumnCollation {
    pub table: String,
    pub column: String,
    pub collation: String,
}

/// How often one collation is used in a schema.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CollationUse {
    pub collation: String,
    /// Tables with this default collation
    pub tables: usize,
    /// Columns that use it although their table's default is another one
    pub columns: usize,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct SchemaOverview {
    /// Default character set / encoding of the schema (MySQL) or database (PostgreSQL)
    pub charset: Option<String>,
    /// Default collation of the schema (MySQL) or database (`datcollate`, PostgreSQL)
    pub collation: Option<String>,
    pub tables: Vec<TableInfo>,
    pub other_collations: Vec<ColumnCollation>,
    /// More tables than the row cap – the list is cut
    pub truncated: bool,
}

/// A non-negative whole number; PostgreSQL may print estimates as floats ("1.2e+06").
fn number(value: Option<&String>) -> Option<i64> {
    let value = value?.trim();
    if let Ok(n) = value.parse::<i64>() {
        return (n >= 0).then_some(n);
    }
    let v = value
        .parse::<f64>()
        .ok()
        .filter(|v| v.is_finite() && *v >= 0.0 && *v < 9.0e18)?;
    #[allow(clippy::cast_possible_truncation)] // checked range above
    Some(v.round() as i64)
}

fn text(value: Option<&String>) -> Option<String> {
    value.map(|v| v.trim().to_owned()).filter(|v| !v.is_empty())
}

impl TableInfo {
    /// Rows: name, type, engine, rows, data, index, free, auto increment, collation, row format, created, updated,
    /// comment. `table` = `None`: every table of the schema (overview); `Some`: only that one (Structure header).
    /// `schema` is the MySQL database / PostgreSQL schema name (`TableRef::schema`).
    pub fn query(engine: DatabaseEngine, schema: &str, table: Option<&str>) -> Option<String> {
        let schema = quote::literal(schema)?;
        let only = match table {
            Some(name) => Some(quote::literal(name)?),
            None => None,
        };
        Some(match engine {
            // ADR 0054: MongoDB / Redis read their structure without SQL (`molecp_data` builds it)
            DatabaseEngine::Mongodb | DatabaseEngine::Redis | DatabaseEngine::Elasticsearch => return None,
            DatabaseEngine::Mysql | DatabaseEngine::Mariadb => {
                let filter = only.map(|n| format!(" AND TABLE_NAME = {n}")).unwrap_or_default();
                format!(
                    "SELECT TABLE_NAME, TABLE_TYPE, ENGINE, TABLE_ROWS, DATA_LENGTH, INDEX_LENGTH, DATA_FREE, AUTO_INCREMENT, \
                     TABLE_COLLATION, ROW_FORMAT, CREATE_TIME, UPDATE_TIME, TABLE_COMMENT FROM information_schema.TABLES \
                     WHERE TABLE_SCHEMA = {schema}{filter} ORDER BY TABLE_NAME"
                )
            }
            DatabaseEngine::Postgresql => {
                let filter = only.map(|n| format!(" AND c.relname = {n}")).unwrap_or_default();
                format!(
                    "SELECT c.relname, CASE c.relkind WHEN 'v' THEN 'VIEW' WHEN 'm' THEN 'MATERIALIZED VIEW' \
                     WHEN 'f' THEN 'FOREIGN TABLE' ELSE 'BASE TABLE' END, am.amname, \
                     CASE WHEN c.relkind IN ('r', 'p', 'm') AND c.reltuples >= 0 THEN c.reltuples::bigint END, \
                     CASE WHEN c.relkind IN ('r', 'p', 'm') THEN pg_table_size(c.oid) END, \
                     CASE WHEN c.relkind IN ('r', 'p', 'm') THEN pg_indexes_size(c.oid) END, NULL, NULL, NULL, NULL, \
                     NULL, NULL, coalesce(obj_description(c.oid, 'pg_class'), '') FROM pg_class c \
                     JOIN pg_namespace n ON n.oid = c.relnamespace LEFT JOIN pg_am am ON am.oid = c.relam \
                     WHERE n.nspname = {schema}{filter} AND c.relkind IN ('r', 'p', 'v', 'm', 'f') ORDER BY c.relname"
                )
            }
            DatabaseEngine::Clickhouse => {
                let filter = only.map(|n| format!(" AND name = {n}")).unwrap_or_default();
                format!(
                    "SELECT name, if(engine LIKE '%View', 'VIEW', 'BASE TABLE'), engine, total_rows, total_bytes, NULL, \
                     NULL, NULL, NULL, NULL, NULL, metadata_modification_time, comment FROM system.tables \
                     WHERE database = {schema}{filter} AND NOT is_temporary ORDER BY name"
                )
            }
            // one file = the schema `main` (ADR 0052); sqlite_master works on every 3.x
            DatabaseEngine::Sqlite => {
                let filter = only.map(|n| format!(" AND name = {n}")).unwrap_or_default();
                format!(
                    "SELECT name, CASE type WHEN 'view' THEN 'VIEW' ELSE 'BASE TABLE' END, NULL, NULL, NULL, NULL, \
                     NULL, NULL, NULL, NULL, NULL, NULL, '' FROM sqlite_master WHERE type IN ('table', 'view') \
                     AND substr(name, 1, 7) <> 'sqlite_'{filter} ORDER BY name"
                )
            }
        })
    }

    /// Rows of [`TableInfo::query`]; rows with fewer columns are skipped.
    pub fn parse(result: &TabularResult) -> Vec<Self> {
        result
            .rows
            .iter()
            .filter(|r| r.len() >= 13)
            .map(|row| {
                let cell = |i: usize| row.get(i).and_then(Option::as_ref);
                let kind = text(cell(1)).unwrap_or_else(|| "BASE TABLE".to_owned());
                let view = kind.contains("VIEW");
                let mut comment = text(cell(12)).unwrap_or_default();
                // MySQL writes "VIEW" as the comment of every view
                if view && comment == "VIEW" {
                    comment.clear();
                }
                Self {
                    name: cell(0).cloned().unwrap_or_default(),
                    view,
                    engine: text(cell(2)),
                    rows: number(cell(3)),
                    data_bytes: number(cell(4)),
                    index_bytes: number(cell(5)),
                    free_bytes: number(cell(6)),
                    auto_increment: number(cell(7)),
                    collation: text(cell(8)),
                    row_format: text(cell(9)),
                    created: text(cell(10)),
                    updated: text(cell(11)),
                    comment,
                    kind,
                }
            })
            .collect()
    }
}

impl SchemaOverview {
    /// One row: default character set and collation of the schema (MySQL) / the connected database (PostgreSQL).
    pub fn schema_query(engine: DatabaseEngine, schema: &str) -> Option<String> {
        let schema = quote::literal(schema)?;
        Some(match engine {
            // ADR 0054: MongoDB / Redis read their structure without SQL (`molecp_data` builds it)
            DatabaseEngine::Mongodb | DatabaseEngine::Redis | DatabaseEngine::Elasticsearch => return None,
            DatabaseEngine::Mysql | DatabaseEngine::Mariadb => format!(
                "SELECT DEFAULT_CHARACTER_SET_NAME, DEFAULT_COLLATION_NAME FROM information_schema.SCHEMATA \
                 WHERE SCHEMA_NAME = {schema}"
            ),
            // the schema exists in the connected database – its collation is the database's
            DatabaseEngine::Postgresql => "SELECT pg_encoding_to_char(encoding), datcollate FROM pg_database \
                 WHERE datname = current_database()"
                .to_owned(),
            DatabaseEngine::Clickhouse => "SELECT 'UTF-8', NULL".to_owned(),
            DatabaseEngine::Sqlite => "SELECT encoding, NULL FROM pragma_encoding".to_owned(),
        })
    }

    /// Rows: table, column, collation – columns whose collation is not their table's default (MySQL) / not the
    /// database's (PostgreSQL), in column order.
    pub fn collations_query(engine: DatabaseEngine, schema: &str) -> Option<String> {
        let schema = quote::literal(schema)?;
        Some(match engine {
            // ADR 0054: MongoDB / Redis read their structure without SQL (`molecp_data` builds it)
            DatabaseEngine::Mongodb | DatabaseEngine::Redis | DatabaseEngine::Elasticsearch => return None,
            DatabaseEngine::Mysql | DatabaseEngine::Mariadb => format!(
                "SELECT c.TABLE_NAME, c.COLUMN_NAME, c.COLLATION_NAME FROM information_schema.COLUMNS c \
                 JOIN information_schema.TABLES t ON t.TABLE_SCHEMA = c.TABLE_SCHEMA AND t.TABLE_NAME = c.TABLE_NAME \
                 WHERE c.TABLE_SCHEMA = {schema} AND c.COLLATION_NAME IS NOT NULL AND t.TABLE_COLLATION IS NOT NULL \
                 AND c.COLLATION_NAME <> t.TABLE_COLLATION ORDER BY c.TABLE_NAME, c.ORDINAL_POSITION"
            ),
            DatabaseEngine::Postgresql => format!(
                "SELECT c.relname, a.attname, co.collname FROM pg_attribute a JOIN pg_class c ON c.oid = a.attrelid \
                 JOIN pg_namespace n ON n.oid = c.relnamespace JOIN pg_collation co ON co.oid = a.attcollation \
                 WHERE n.nspname = {schema} AND c.relkind IN ('r', 'p', 'v', 'm', 'f') AND a.attnum > 0 \
                 AND NOT a.attisdropped AND co.collname <> '{POSTGRES_DEFAULT_COLLATION}' ORDER BY c.relname, a.attnum"
            ),
            // no per-column collations worth listing
            DatabaseEngine::Clickhouse | DatabaseEngine::Sqlite => "SELECT '', '', '' WHERE 1 = 0".to_owned(),
        })
    }

    /// Builds the overview from the three results; `truncated`: the table list hit the row cap.
    pub fn parse(schema: &TabularResult, tables: &TabularResult, collations: &TabularResult, truncated: bool) -> Self {
        let first = schema.rows.first();
        let cell = |i: usize| first.and_then(|r| r.get(i)).and_then(Option::as_ref);
        let other_collations = collations
            .rows
            .iter()
            .filter(|r| r.len() >= 3)
            .filter_map(|r| {
                Some(ColumnCollation {
                    table: r[0].clone()?,
                    column: r[1].clone()?,
                    collation: r[2].clone()?,
                })
            })
            .collect();
        Self {
            charset: text(cell(0)),
            collation: text(cell(1)),
            tables: TableInfo::parse(tables),
            other_collations,
            truncated,
        }
    }

    /// Collations in use, most used first: table defaults plus columns that deviate from theirs. More than one entry
    /// = joins across these tables/columns may need `COLLATE`.
    pub fn collation_uses(&self) -> Vec<CollationUse> {
        let mut uses: Vec<CollationUse> = Vec::new();
        let mut add = |name: &str, table: bool| {
            let index = uses.iter().position(|u| u.collation == name).unwrap_or_else(|| {
                uses.push(CollationUse {
                    collation: name.to_owned(),
                    tables: 0,
                    columns: 0,
                });
                uses.len() - 1
            });
            if let Some(entry) = uses.get_mut(index) {
                if table {
                    entry.tables += 1;
                } else {
                    entry.columns += 1;
                }
            }
        };
        for table in &self.tables {
            if let Some(collation) = &table.collation {
                add(collation, true);
            }
        }
        for column in &self.other_collations {
            add(&column.collation, false);
        }
        uses.sort_by(|a, b| {
            (b.tables + b.columns)
                .cmp(&(a.tables + a.columns))
                .then(a.collation.cmp(&b.collation))
        });
        uses
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    const MYSQL: DatabaseEngine = DatabaseEngine::Mysql;

    #[test]
    fn overview_from_mysql_output() {
        let schema = TabularResult::parse("a\tb\nutf8mb4\tutf8mb4_0900_ai_ci\n", true);
        let tables = TabularResult::parse(
            "n\tt\te\tr\td\ti\tf\ta\tc\trf\tct\tut\tcm\n\
             orders\tBASE TABLE\tInnoDB\t5000\t1589248\t360448\t4194304\t5001\tutf8mb4_0900_ai_ci\tDynamic\t2026-01-02 10:00:00\tNULL\tOne row per order\n\
             legacy\tBASE TABLE\tMyISAM\t12\t16384\t2048\t0\tNULL\tlatin1_swedish_ci\tFixed\t2019-05-01 08:00:00\t2026-11-20 16:02:11\t\n\
             v_open\tVIEW\tNULL\tNULL\tNULL\tNULL\tNULL\tNULL\tNULL\tNULL\t2026-01-02 10:00:00\tNULL\tVIEW\n",
            true,
        );
        let collations = TabularResult::parse(
            "t\tc\tl\norders\tcode\tutf8mb4_bin\norders\tname\tlatin1_swedish_ci\n",
            true,
        );
        let overview = SchemaOverview::parse(&schema, &tables, &collations, false);
        assert_eq!(overview.collation.as_deref(), Some("utf8mb4_0900_ai_ci"));
        assert_eq!(overview.tables.len(), 3);
        let orders = &overview.tables[0];
        assert_eq!(orders.rows, Some(5000));
        assert_eq!(orders.index_bytes, Some(360_448));
        assert_eq!(orders.auto_increment, Some(5001));
        assert_eq!(orders.updated, None);
        let view = &overview.tables[2];
        assert!(view.view && view.comment.is_empty() && view.engine.is_none() && view.rows.is_none());
        let uses = overview.collation_uses();
        assert_eq!(
            uses.iter()
                .map(|u| (u.collation.as_str(), u.tables, u.columns))
                .collect::<Vec<_>>(),
            [
                ("latin1_swedish_ci", 1, 1),
                ("utf8mb4_0900_ai_ci", 1, 0),
                ("utf8mb4_bin", 0, 1)
            ]
        );
    }

    #[test]
    fn queries_quote_names() {
        assert!(TableInfo::query(MYSQL, "a\\b", None).is_none());
        assert!(
            TableInfo::query(MYSQL, "shop", Some("o'k"))
                .unwrap()
                .contains("TABLE_NAME = 'o''k'")
        );
        assert!(!TableInfo::query(MYSQL, "shop", None).unwrap().contains("TABLE_NAME ="));
        assert!(
            TableInfo::query(DatabaseEngine::Postgresql, "public", Some("t"))
                .unwrap()
                .contains("c.relname = 't'")
        );
        assert!(SchemaOverview::collations_query(MYSQL, "x\u{1}").is_none());
    }
}
