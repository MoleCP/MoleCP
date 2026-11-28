//! Database prefix for the table names of a query (`qualify::tables`): a remote MCP server's query tool that takes
//! only the SQL text has no default database, and MySQL runs one statement only (no `USE`) – "SELECT * FROM
//! contracts" with `shop_dev` chosen in the Query tab failed with "No database selected" (2026-11-26, ADR 0036).
//!
//! Runs **before** the read-only check (the check stays the last step). Only names right after FROM / JOIN (and the
//! further tables of a FROM list) that are tables of the chosen database get the prefix – never strings, comments,
//! columns, CTE names, subqueries, already qualified names or the FROM inside `EXTRACT(… FROM …)`.

use molecp_core::models::DatabaseEngine;

use crate::lexer::{SqlToken, TokenKind, tokens_utf16};
use crate::quote;
use crate::text::utf16;

/// Keywords that may stand inside a FROM list without ending it (join syntax, aliases).
const FROM_LIST: &[&str] = &[
    "as",
    "join",
    "left",
    "right",
    "inner",
    "outer",
    "cross",
    "natural",
    "straight_join",
    "lateral",
    "full",
];

/// `sql` with `` `database`. `` in front of every table reference of `database` (`tables`: its table names, compared
/// case-insensitively). MySQL only – PostgreSQL's "database" is not a name prefix; the text is returned unchanged.
pub fn tables(sql: &str, database: &str, tables: &[String], engine: DatabaseEngine) -> String {
    if engine != DatabaseEngine::Mysql || database.is_empty() || tables.is_empty() {
        return sql.to_owned();
    }
    let u = utf16(sql);
    let toks = tokens_utf16(&u, engine);
    let text = |t: &SqlToken| String::from_utf16_lossy(&u[t.range.location..t.range.end()]);
    let gap = |from: usize, to: usize| String::from_utf16_lossy(&u[from..to]);
    let known = |name: &str| tables.iter().any(|t| t.eq_ignore_ascii_case(name));

    // CTE names (`name AS (`) are not tables
    let mut ctes: Vec<String> = Vec::new();
    for (i, t) in toks.iter().enumerate() {
        if is_name(t)
            && let (Some(next), Some(after)) = (toks.get(i + 1), toks.get(i + 2))
            && next.kind == TokenKind::Keyword
            && text(next).eq_ignore_ascii_case("as")
            && gap(next.range.end(), after.range.location)
                .trim_start()
                .starts_with('(')
        {
            ctes.push(unquoted(&text(t)));
        }
    }

    let prefix = format!("{}.", quote::identifier(database, engine));
    let mut inserts: Vec<usize> = Vec::new();
    let mut depth: usize = 0;
    let mut selects: Vec<usize> = Vec::new(); // paren depth of each open SELECT
    let mut from_list = false; // inside a FROM list: a comma starts the next table
    let mut expect_table = false;
    let mut previous_end = 0;
    for (i, t) in toks.iter().enumerate() {
        let before = gap(previous_end, t.range.location);
        for c in before.chars() {
            match c {
                '(' => depth += 1,
                ')' => {
                    depth = depth.saturating_sub(1);
                    while selects.last().is_some_and(|d| *d > depth) {
                        selects.pop();
                    }
                }
                ',' if from_list && selects.last() == Some(&depth) => expect_table = true,
                _ => {}
            }
        }
        if before.contains('(') {
            expect_table = false; // subquery or function call, not a table name
        }
        match t.kind {
            TokenKind::Keyword => {
                let word = text(t).to_ascii_lowercase();
                match word.as_str() {
                    "select" => selects.push(depth),
                    "from" if selects.last() == Some(&depth) => {
                        from_list = true;
                        expect_table = true;
                    }
                    "join" => {
                        from_list = true;
                        expect_table = true;
                    }
                    w if FROM_LIST.contains(&w) => {}
                    _ => {
                        from_list = false;
                        expect_table = false;
                    }
                }
            }
            TokenKind::Identifier | TokenKind::QuotedIdentifier if expect_table => {
                expect_table = false;
                let qualified_before = before.trim_end().ends_with('.');
                let qualified_after = toks
                    .get(i + 1)
                    .map_or_else(|| gap(t.range.end(), u.len()), |n| gap(t.range.end(), n.range.location))
                    .trim_start()
                    .starts_with('.');
                let name = unquoted(&text(t));
                if !qualified_before
                    && !qualified_after
                    && known(&name)
                    && !ctes.iter().any(|c| c.eq_ignore_ascii_case(&name))
                {
                    inserts.push(t.range.location);
                }
            }
            _ => expect_table = false,
        }
        previous_end = t.range.end();
    }

    let mut out: Vec<u16> = Vec::with_capacity(u.len() + inserts.len() * (prefix.len() + 2));
    let prefix_u = utf16(&prefix);
    let mut last = 0;
    for at in inserts {
        out.extend_from_slice(&u[last..at]);
        out.extend_from_slice(&prefix_u);
        last = at;
    }
    out.extend_from_slice(&u[last..]);
    String::from_utf16_lossy(&out)
}

fn is_name(t: &SqlToken) -> bool {
    matches!(t.kind, TokenKind::Identifier | TokenKind::QuotedIdentifier)
}

/// A quoted identifier without its quotes (doubled quote characters inside become one); plain names unchanged.
fn unquoted(name: &str) -> String {
    let mut chars = name.chars();
    match (chars.next(), name.chars().last()) {
        (Some(q @ ('`' | '"')), Some(end)) if end == q && name.len() >= 2 => {
            let inner = &name[1..name.len() - 1];
            inner.replace(&format!("{q}{q}"), &q.to_string())
        }
        _ => name.to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn q(sql: &str) -> String {
        let t: Vec<String> = ["contracts", "customers", "leads", "payments"]
            .iter()
            .map(|s| (*s).to_owned())
            .collect();
        tables(sql, "shop_dev", &t, DatabaseEngine::Mysql)
    }

    #[test]
    fn prefixes_table_references_only() {
        assert_eq!(
            q("SELECT * FROM contracts LIMIT 1"),
            "SELECT * FROM `shop_dev`.contracts LIMIT 1"
        );
        assert_eq!(
            q("select c.id from contracts c join customers cu on cu.id = c.customer_id"),
            "select c.id from `shop_dev`.contracts c join `shop_dev`.customers cu on cu.id = c.customer_id"
        );
        assert_eq!(
            q("SELECT * FROM contracts AS c, `customers` x WHERE 1"),
            "SELECT * FROM `shop_dev`.contracts AS c, `shop_dev`.`customers` x WHERE 1"
        );
        assert_eq!(
            q("SELECT * FROM leads LEFT OUTER JOIN payments p USING (id)"),
            "SELECT * FROM `shop_dev`.leads LEFT OUTER JOIN `shop_dev`.payments p USING (id)"
        );
    }

    #[test]
    fn leaves_everything_else_alone() {
        // already qualified, unknown tables, strings, comments, columns
        assert_eq!(
            q("SELECT * FROM finance_dev.contracts"),
            "SELECT * FROM finance_dev.contracts"
        );
        assert_eq!(q("SELECT * FROM bookings"), "SELECT * FROM bookings");
        assert_eq!(
            q("SELECT 'from contracts' FROM dual"),
            "SELECT 'from contracts' FROM dual"
        );
        assert_eq!(
            q("SELECT contracts FROM x -- from contracts"),
            "SELECT contracts FROM x -- from contracts"
        );
        // EXTRACT(… FROM …) is not a FROM clause
        assert_eq!(
            q("SELECT EXTRACT(YEAR FROM contracts) FROM leads"),
            "SELECT EXTRACT(YEAR FROM contracts) FROM `shop_dev`.leads"
        );
        // CTE names and subqueries
        assert_eq!(
            q("WITH contracts AS (SELECT * FROM leads) SELECT * FROM contracts"),
            "WITH contracts AS (SELECT * FROM `shop_dev`.leads) SELECT * FROM contracts"
        );
        assert_eq!(
            q("SELECT * FROM (SELECT id FROM payments) p, customers"),
            "SELECT * FROM (SELECT id FROM `shop_dev`.payments) p, `shop_dev`.customers"
        );
        // commas outside the FROM list
        assert_eq!(
            q("SELECT a, customers FROM leads WHERE x IN (1, 2)"),
            "SELECT a, customers FROM `shop_dev`.leads WHERE x IN (1, 2)"
        );
        // PostgreSQL / no database: unchanged
        let t = vec!["contracts".to_owned()];
        assert_eq!(
            tables("SELECT * FROM contracts", "db", &t, DatabaseEngine::Postgresql),
            "SELECT * FROM contracts"
        );
        assert_eq!(
            tables("SELECT * FROM contracts", "", &t, DatabaseEngine::Mysql),
            "SELECT * FROM contracts"
        );
    }

    #[test]
    fn database_name_is_quoted() {
        let t = vec!["t".to_owned()];
        assert_eq!(
            tables("SELECT * FROM t", "we`ird", &t, DatabaseEngine::Mysql),
            "SELECT * FROM `we``ird`.t"
        );
    }
}
