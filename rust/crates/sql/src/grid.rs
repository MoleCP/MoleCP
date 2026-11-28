//! Text helpers of the Data grid and its popovers: copy formats, menu
//! titles, row estimates, shortened ENUM/SET types and the filter history. UI state stays in the frontend.

use molecp_core::models::DatabaseEngine;

use crate::lexer::{self, TokenKind};
use crate::quote;

/// Number of filters remembered per "server|table".
pub const FILTER_HISTORY_LIMIT: usize = 10;

/// Filter history: newest first, no duplicates, at most `FILTER_HISTORY_LIMIT`.
pub fn remembered(filter: &str, list: &[String]) -> Vec<String> {
    std::iter::once(filter.to_owned())
        .chain(list.iter().filter(|f| *f != filter).cloned())
        .take(FILTER_HISTORY_LIMIT)
        .collect()
}

/// `enum('S','M',…)` → `enum(7)`, `set(…)` → `set(3)` – the full type is in the tooltip.
pub fn short_type(type_name: &str) -> String {
    let lower = type_name.to_lowercase();
    for prefix in ["enum(", "set("] {
        if lower.starts_with(prefix) {
            let values = lexer::tokens(type_name, DatabaseEngine::Mysql)
                .iter()
                .filter(|t| t.kind == TokenKind::String)
                .count();
            let head: String = type_name.chars().take(prefix.len() - 1).collect();
            return format!("{head}({values})");
        }
    }
    type_name.to_owned()
}

/// Values of an ENUM/SET type as written (with quotes) – tooltip list.
pub fn enum_values(type_name: &str) -> Vec<String> {
    let u = crate::text::utf16(type_name);
    lexer::tokens_utf16(&u, DatabaseEngine::Mysql)
        .into_iter()
        .filter(|t| t.kind == TokenKind::String)
        .map(|t| lexer::text_of(&u, t.range))
        .collect()
}

/// Row estimate in the table tree: 999, 12k, 1.2M (`%.0f` / `%.1f`, ties to even like printf).
pub fn compact_rows(rows: i64) -> String {
    #[allow(clippy::cast_precision_loss)] // row estimates far below 2^52
    let value = rows as f64;
    if rows < 1000 {
        rows.to_string()
    } else if rows < 1_000_000 {
        format!("{:.0}k", value / 1000.0)
    } else {
        format!("{:.1}M", value / 1_000_000.0)
    }
}

/// One cell for "Copy Row(s)" (tab separated): NULL as text, tabs and line breaks as spaces.
pub fn tsv_cell(value: Option<&str>) -> String {
    value.unwrap_or("NULL").replace(['\t', '\n'], " ")
}

/// "Copy Row(s)": header line + the rows, tab separated.
pub fn copy_rows(columns: &[String], rows: &[&[Option<String>]]) -> String {
    let mut lines = vec![columns.join("\t")];
    for row in rows {
        lines.push(
            row.iter()
                .map(|v| tsv_cell(v.as_deref()))
                .collect::<Vec<_>>()
                .join("\t"),
        );
    }
    lines.join("\n")
}

/// "Copy “col” of n Rows (comma separated)": SQL values (numbers plain, text quoted), NULL for NULL and for values
/// that cannot be quoted.
pub fn copy_values_list(values: &[Option<String>]) -> String {
    values
        .iter()
        .map(|v| v.as_deref().and_then(quote::value).unwrap_or_else(|| "NULL".to_owned()))
        .collect::<Vec<_>>()
        .join(", ")
}

/// Value in a menu title, cut at 30 characters.
pub fn short_value(value: &str) -> String {
    if value.chars().count() > 30 {
        format!("{}…", value.chars().take(30).collect::<String>())
    } else {
        value.to_owned()
    }
}

/// Title of the grid's quick filter menu item.
pub fn filter_menu_title(column: &str, selected: usize, value: Option<&str>) -> String {
    if selected > 1 {
        return format!("Filter: {column} IN ({selected} values)");
    }
    match value {
        None => format!("Filter: {column} IS NULL"),
        Some(v) => format!("Filter: {column} = {}", short_value(v)),
    }
}

/// Key for hidden columns / filter history of a table.
pub fn table_key(server: &str, table_qualified_name: &str) -> String {
    format!("{server}|{table_qualified_name}")
}

/// Key for hidden columns of a query tab.
pub fn query_key(server: &str, query_id: &str) -> String {
    format!("{server}|query:{query_id}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn helpers() {
        assert_eq!(compact_rows(999), "999");
        assert_eq!(compact_rows(1500), "2k");
        assert_eq!(compact_rows(2500), "2k");
        assert_eq!(compact_rows(999_500), "1000k");
        assert_eq!(compact_rows(1_250_000), "1.2M");
        assert_eq!(compact_rows(1_350_000), "1.4M");
        assert_eq!(
            copy_values_list(&[Some("1".into()), None, Some("a'b".into()), Some("x\\y".into())]),
            "1, NULL, 'a''b', NULL"
        );
        assert_eq!(
            filter_menu_title("n", 1, Some(&"x".repeat(31))),
            format!("Filter: n = {}…", "x".repeat(30))
        );
        assert_eq!(
            copy_rows(&["a".into(), "b".into()], &[&[Some("1\t2".into()), None]]),
            "a\tb\n1 2\tNULL"
        );
        assert_eq!(enum_values("enum('a','b')"), vec!["'a'", "'b'"]);
    }
}
