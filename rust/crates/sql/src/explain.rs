//! "Explain" of the Query tab (ADR 0080): the plan of a SELECT. SECURITY-CRITICAL: `EXPLAIN ANALYZE` runs the statement
//! (PostgreSQL even writes), so the user's text must never reach the place where an option could stand.
//!
//! [`statement`] is the only way to an EXPLAIN here: `check_select` on the user's text (it starts with SELECT / WITH –
//! never with `(` or `ANALYZE`), then a fixed prefix per engine, then `read_only::check` on the result as the last step,
//! which must hand it back unchanged. The read-only transaction stays the actual protection.
//!
//! [`plan`] names only what the plan itself says (a full scan, the planner's row estimate) – no advice.

use molecp_core::models::DatabaseEngine;

use crate::read_only::{self, Rejection};
use crate::tabular::TabularResult;

/// The fixed text in front of the checked SELECT; `None` = no Explain for this engine.
fn prefix(engine: DatabaseEngine) -> Option<&'static str> {
    match engine {
        // the format is named: `explain_format` (MySQL 8.0.32+) may default to a tree
        DatabaseEngine::Mysql | DatabaseEngine::Mariadb => Some("EXPLAIN FORMAT=TRADITIONAL "),
        DatabaseEngine::Postgresql => Some("EXPLAIN "),
        DatabaseEngine::Sqlite => Some("EXPLAIN QUERY PLAN "),
        // `indexes`: parts / granules read, the only certain hint at a full scan
        DatabaseEngine::Clickhouse => Some("EXPLAIN indexes = 1 "),
        DatabaseEngine::Mongodb | DatabaseEngine::Redis | DatabaseEngine::Elasticsearch => None,
    }
}

/// The EXPLAIN of a statement from the editor (after the variable substitution). Nothing may change the text after it.
pub fn statement(sql: &str, engine: DatabaseEngine) -> Result<String, Rejection> {
    let Some(prefix) = prefix(engine) else {
        return Err(Rejection::new("Explain is not available for this database"));
    };
    let select = read_only::check_select(sql, engine)?;
    let explain = format!("{prefix}{select}");
    let checked = read_only::check(&explain, engine)?;
    if checked != explain {
        return Err(Rejection::new("the statement cannot be explained – simplify it"));
    }
    Ok(explain)
}

/// A certain statement of the plan.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Fact {
    pub text: String,
    /// Line of [`Plan::lines`] (or row of the grid) it stands in.
    pub line: usize,
}

/// A plan for the UI. `lines` is empty when the plan is a table (MySQL / `MariaDB`) – the grid shows it.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Plan {
    pub lines: Vec<String>,
    pub facts: Vec<Fact>,
}

pub fn plan(result: &TabularResult, engine: DatabaseEngine) -> Plan {
    match engine {
        DatabaseEngine::Mysql | DatabaseEngine::Mariadb => Plan {
            lines: Vec::new(),
            facts: mysql_facts(result),
        },
        DatabaseEngine::Postgresql => {
            let lines = first_column(result);
            let facts = facts_of(&lines, |_, line| postgres_fact(line));
            Plan { lines, facts }
        }
        DatabaseEngine::Clickhouse => {
            let lines = first_column(result);
            let facts = clickhouse_facts(&lines);
            Plan { lines, facts }
        }
        DatabaseEngine::Sqlite => {
            let lines = sqlite_tree(result);
            let facts = facts_of(&lines, sqlite_fact);
            Plan { lines, facts }
        }
        DatabaseEngine::Mongodb | DatabaseEngine::Redis | DatabaseEngine::Elasticsearch => Plan::default(),
    }
}

fn first_column(result: &TabularResult) -> Vec<String> {
    result
        .rows
        .iter()
        .map(|r| r.first().cloned().flatten().unwrap_or_default())
        .collect()
}

fn facts_of(lines: &[String], fact: impl Fn(&[String], &str) -> Option<String>) -> Vec<Fact> {
    lines
        .iter()
        .enumerate()
        .filter_map(|(i, line)| fact(&lines[..i], line).map(|text| Fact { text, line: i }))
        .collect()
}

/// 1234567 → "1,234,567"; anything that is no whole number as it is.
fn grouped(number: &str) -> String {
    if number.is_empty() || !number.bytes().all(|b| b.is_ascii_digit()) {
        return number.to_owned();
    }
    let mut out = String::new();
    for (i, c) in number.chars().enumerate() {
        if i > 0 && (number.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    out
}

/// `type` ALL = every row of the table, `index` = every entry of an index. `<derived2>` & co. are no tables.
fn mysql_facts(result: &TabularResult) -> Vec<Fact> {
    let column = |name: &str| result.columns.iter().position(|c| c.eq_ignore_ascii_case(name));
    let (Some(table), Some(kind), Some(rows)) = (column("table"), column("type"), column("rows")) else {
        return Vec::new();
    };
    let key = column("key");
    let value = |row: &[Option<String>], i: usize| row.get(i).cloned().flatten().unwrap_or_default();
    result
        .rows
        .iter()
        .enumerate()
        .filter_map(|(line, row)| {
            let name = value(row, table);
            if name.is_empty() || name.starts_with('<') {
                return None;
            }
            let estimate = match value(row, rows) {
                n if n.is_empty() => String::new(),
                n => format!(" – about {} rows to read", grouped(&n)),
            };
            let text = match value(row, kind).to_lowercase().as_str() {
                "all" => format!("Full table scan: {name}{estimate}"),
                "index" => {
                    let index = key.map(|k| value(row, k)).unwrap_or_default();
                    format!("Full index scan: {name}, index {index}{estimate}")
                }
                _ => return None,
            };
            Some(Fact { text, line })
        })
        .collect()
}

/// `  ->  Seq Scan on orders o  (cost=0.00..18.50 rows=850 width=36)`: the estimate is what is left after the filter,
/// not what is read – the text says so.
fn postgres_fact(line: &str) -> Option<String> {
    let node = line.trim_start().trim_start_matches("->").trim_start();
    let rest = node
        .strip_prefix("Seq Scan on ")
        .or_else(|| node.strip_prefix("Parallel Seq Scan on "))?;
    let (table, costs) = rest.split_once("  (").unwrap_or((rest, ""));
    let rows = costs
        .split_whitespace()
        .find_map(|w| w.strip_prefix("rows="))
        .map_or(String::new(), |n| {
            format!(" – about {} rows expected after the filter", grouped(n))
        });
    Some(format!("Full table scan: {}{rows}", table.trim_end()))
}

/// The sqlite3 shell draws the plan itself, whatever the output mode – it arrives as the "header" of an empty result:
/// `QUERY PLAN`, then `|--SCAN o`, `` `--LIST SUBQUERY 1 ``, three characters per level. Shown as an indented list.
fn sqlite_tree(result: &TabularResult) -> Vec<String> {
    result
        .columns
        .first()
        .map(|text| text.lines().skip(1).map(sqlite_line).collect())
        .unwrap_or_default()
}

fn sqlite_line(line: &str) -> String {
    let (mut level, mut rest) = (0, line);
    while let Some(next) = rest.strip_prefix("|  ").or_else(|| rest.strip_prefix("   ")) {
        level += 1;
        rest = next;
    }
    let text = rest
        .strip_prefix("|--")
        .or_else(|| rest.strip_prefix("`--"))
        .unwrap_or(rest);
    format!("{}{text}", "  ".repeat(level))
}

/// `SCAN orders`, `SCAN TABLE orders AS o` (before 3.36), `SCAN o USING [COVERING] INDEX x` – not a subquery, a
/// constant row, a virtual table or the result of a materialized CTE (`before`).
fn sqlite_fact(before: &[String], line: &str) -> Option<String> {
    let rest = line.trim_start().strip_prefix("SCAN ")?;
    let rest = rest.strip_prefix("TABLE ").unwrap_or(rest);
    if rest.starts_with('(') || rest.starts_with("CONSTANT ROW") || rest.starts_with("SUBQUERY") {
        return None;
    }
    let (name, index) = rest.split_once(" USING ").map_or((rest, None), |(n, i)| (n, Some(i)));
    let name = name.split(" VIRTUAL TABLE").next().unwrap_or(name);
    let temporary = before.iter().any(|l| {
        l.trim_start()
            .strip_prefix("MATERIALIZE ")
            .or_else(|| l.trim_start().strip_prefix("CO-ROUTINE "))
            .is_some_and(|n| n == name)
    });
    if temporary || rest.contains(" VIRTUAL TABLE") {
        return None;
    }
    Some(match index {
        Some(index) => format!("Full index scan: {name}, {}", lower_kind(index)),
        None => format!("Full table scan: {name}"),
    })
}

/// `COVERING INDEX i_total` → `covering index i_total` (the name keeps its case).
fn lower_kind(index: &str) -> String {
    index.split_once("INDEX ").map_or_else(
        || index.to_owned(),
        |(kind, name)| format!("{}index {name}", kind.to_lowercase()),
    )
}

/// `ReadFromMergeTree (shop.events)` with its `Granules: 12/12` lines: every index step narrows, so the last one says
/// what is read. All of them = the whole table.
fn clickhouse_facts(lines: &[String]) -> Vec<Fact> {
    struct Read<'a> {
        line: usize,
        table: &'a str,
        granules: Option<(&'a str, &'a str)>,
    }
    let mut reads: Vec<Read> = Vec::new();
    for (line, text) in lines.iter().enumerate() {
        let node = text.trim();
        if let Some((_, table)) = node.strip_prefix("ReadFrom").and_then(|r| r.split_once('(')) {
            reads.push(Read {
                line,
                table: table.trim_end_matches(')'),
                granules: None,
            });
        } else if let Some(granules) = node.strip_prefix("Granules: ").and_then(|g| g.split_once('/'))
            && let Some(read) = reads.last_mut()
        {
            read.granules = Some(granules);
        }
    }
    reads
        .into_iter()
        .filter_map(|r| {
            let (read, all) = r.granules?;
            (read == all && all != "0").then(|| Fact {
                text: format!(
                    "Full table scan: {} – all {} {}",
                    r.table,
                    grouped(all),
                    if all == "1" { "granule" } else { "granules" }
                ),
                line: r.line,
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rows(columns: &[&str], rows: &[&[&str]]) -> TabularResult {
        TabularResult::new(
            columns.iter().map(|c| (*c).to_owned()).collect(),
            rows.iter()
                .map(|r| r.iter().map(|v| (*v != "NULL").then(|| (*v).to_owned())).collect())
                .collect(),
        )
    }

    fn texts(plan: &Plan) -> Vec<&str> {
        plan.facts.iter().map(|f| f.text.as_str()).collect()
    }

    #[test]
    fn mysql() {
        let p = plan(
            &rows(
                &["id", "select_type", "table", "type", "key", "rows", "Extra"],
                &[
                    &["1", "PRIMARY", "<derived2>", "ALL", "NULL", "9", ""],
                    &["1", "PRIMARY", "o", "ALL", "NULL", "1234567", "Using where"],
                    &["1", "PRIMARY", "c", "eq_ref", "PRIMARY", "1", ""],
                    &["2", "DERIVED", "p", "index", "i_sku", "40", "Using index"],
                    &["NULL", "UNION RESULT", "<union1,2>", "ALL", "NULL", "NULL", ""],
                ],
            ),
            DatabaseEngine::Mysql,
        );
        assert!(p.lines.is_empty());
        assert_eq!(
            texts(&p),
            [
                "Full table scan: o – about 1,234,567 rows to read",
                "Full index scan: p, index i_sku – about 40 rows to read"
            ]
        );
        assert_eq!(p.facts[0].line, 1);
    }

    #[test]
    fn postgres() {
        let p = plan(
            &rows(
                &["QUERY PLAN"],
                &[
                    &["Hash Join  (cost=1.0..2.0 rows=5 width=8)"],
                    &["  ->  Parallel Seq Scan on shop.orders o  (cost=0.00..18.50 rows=8500 width=36)"],
                    &["        Filter: (note = 'Seq Scan on x  (rows=1'::text)"],
                    &["  ->  Index Scan using c_pk on customers  (cost=0.1..1 rows=1 width=4)"],
                ],
            ),
            DatabaseEngine::Postgresql,
        );
        assert_eq!(p.lines.len(), 4);
        assert_eq!(
            texts(&p),
            ["Full table scan: shop.orders o – about 8,500 rows expected after the filter"]
        );
    }

    #[test]
    fn sqlite() {
        // as the shell prints it (3.45, `.mode ascii`)
        let text = "QUERY PLAN\n|--MATERIALIZE recent\n|  `--SCAN orders\n|--SCAN recent\n\
                    |--SCAN c USING COVERING INDEX i_Name\n|--SCAN CONSTANT ROW\n\
                    `--SEARCH p USING INTEGER PRIMARY KEY (rowid=?)\n";
        let p = plan(&crate::sqlite::parse(text), DatabaseEngine::Sqlite);
        assert_eq!(p.lines.len(), 6);
        assert_eq!(p.lines[1], "  SCAN orders");
        assert_eq!(p.lines[5], "SEARCH p USING INTEGER PRIMARY KEY (rowid=?)");
        assert_eq!(
            texts(&p),
            ["Full table scan: orders", "Full index scan: c, covering index i_Name"]
        );
    }

    #[test]
    fn clickhouse() {
        let line = |s: &'static str| -> &'static [&'static str] { Box::leak(Box::new([s])) };
        let p = plan(
            &rows(
                &["explain"],
                &[
                    line("Expression"),
                    line("  ReadFromMergeTree (shop.events)"),
                    line("  Indexes:"),
                    line("    PrimaryKey"),
                    line("      Condition: true"),
                    line("      Granules: 1200/1200"),
                    line("  ReadFromMergeTree (shop.orders)"),
                    line("      Granules: 4/4"),
                    line("      Granules: 1/4"),
                ],
            ),
            DatabaseEngine::Clickhouse,
        );
        assert_eq!(texts(&p), ["Full table scan: shop.events – all 1,200 granules"]);
    }
}
