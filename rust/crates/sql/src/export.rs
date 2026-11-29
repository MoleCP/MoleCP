//! Export rendering of the Data tab (formats, options, rendering).
//! An export is the only way row data reaches the disk – only by the user's explicit Save (ADR 0027); writing the
//! file belongs to the caller.

use std::fmt::Write as _;

use molecp_core::models::DatabaseEngine;
use serde::{Deserialize, Serialize};

use crate::binary;
use crate::kind::ColumnKind;
use crate::quote;
use crate::tabular::TabularResult;
use crate::text::is_number_with_exponent;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ExportFormat {
    Csv,
    Json,
    Sql,
    Markdown,
}

impl ExportFormat {
    pub const ALL: [Self; 4] = [Self::Csv, Self::Json, Self::Sql, Self::Markdown];

    pub fn title(self) -> &'static str {
        match self {
            Self::Csv => "CSV / TSV",
            Self::Json => "JSON",
            Self::Sql => "SQL INSERT",
            Self::Markdown => "Markdown table",
        }
    }

    pub fn file_extension(self) -> &'static str {
        match self {
            Self::Csv => "csv",
            Self::Json => "json",
            Self::Sql => "sql",
            Self::Markdown => "md",
        }
    }
}

/// Settings of the export sheet (setting `dataExportOptions`, JSON with these keys – every key required; unreadable
/// data gives the defaults).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[allow(clippy::struct_excessive_bools)] // independent switches of the export sheet, stored keys
pub struct ExportOptions {
    pub format: ExportFormat,
    /// CSV: "," ";" or "\t"
    pub delimiter: String,
    pub header: bool,
    /// CSV: quote every field (else only when needed)
    pub quote_all: bool,
    /// CSV/Markdown: how NULL is written ("" or "NULL")
    pub null_text: String,
    /// UTF-8 byte order mark (Excel recognizes UTF-8 then)
    pub bom: bool,
    /// CRLF line ends (Excel/Windows)
    pub crlf: bool,
    /// SQL: rows per INSERT statement
    pub rows_per_insert: i64,
    /// SQL: table name in the INSERT statements
    pub table_name: String,
}

/// Settings key of the export options.
pub const OPTIONS_KEY: &str = "dataExportOptions";

impl Default for ExportOptions {
    fn default() -> Self {
        Self {
            format: ExportFormat::Csv,
            delimiter: ",".to_owned(),
            header: true,
            quote_all: false,
            null_text: String::new(),
            bom: false,
            crlf: false,
            rows_per_insert: 100,
            table_name: "export".to_owned(),
        }
    }
}

impl ExportOptions {
    /// Excel with German settings: semicolon, BOM, CRLF.
    pub fn excel() -> Self {
        Self {
            delimiter: ";".to_owned(),
            bom: true,
            crlf: true,
            ..Self::default()
        }
    }

    pub fn from_json(data: &[u8]) -> Self {
        serde_json::from_slice(data).unwrap_or_default()
    }

    pub fn to_json(&self) -> Option<Vec<u8>> {
        serde_json::to_vec(self).ok()
    }
}

/// The exported text. `columns`: indexes into `result.columns` (visible columns, in order); `kinds`: per result
/// column (numbers stay unquoted in JSON/SQL, JSON columns become JSON in a JSON export).
pub fn render(
    result: &TabularResult,
    columns: &[usize],
    kinds: &[ColumnKind],
    options: &ExportOptions,
    engine: DatabaseEngine,
) -> String {
    let names: Vec<String> = columns
        .iter()
        .map(|&i| {
            result
                .columns
                .get(i)
                .cloned()
                .unwrap_or_else(|| format!("column{}", i + 1))
        })
        .collect();
    let value = |row: &[Option<String>], index: usize| row.get(index).cloned().flatten();
    let kind = |index: usize| kinds.get(index).copied().unwrap_or(ColumnKind::Text);
    let newline = if options.crlf { "\r\n" } else { "\n" };
    let mut lines: Vec<String> = Vec::new();

    match options.format {
        ExportFormat::Csv => {
            let delimiter = if options.delimiter.is_empty() {
                ","
            } else {
                options.delimiter.as_str()
            };
            let field = |text: &str| -> String {
                let needs = options.quote_all
                    || text.contains(delimiter)
                    || text.contains('"')
                    || text.contains('\n')
                    || text.contains('\r')
                    || text.starts_with(' ')
                    || text.ends_with(' ');
                if needs {
                    format!("\"{}\"", text.replace('"', "\"\""))
                } else {
                    text.to_owned()
                }
            };
            if options.header {
                lines.push(names.iter().map(|n| field(n)).collect::<Vec<_>>().join(delimiter));
            }
            for row in &result.rows {
                lines.push(
                    columns
                        .iter()
                        .map(|&i| value(row, i).map_or_else(|| options.null_text.clone(), |v| field(&v)))
                        .collect::<Vec<_>>()
                        .join(delimiter),
                );
            }
        }
        ExportFormat::Json => {
            let mut objects: Vec<String> = Vec::new();
            for row in &result.rows {
                let pairs: Vec<String> = names
                    .iter()
                    .zip(columns)
                    .map(|(name, &index)| {
                        let key = json_string(name);
                        let Some(text) = value(row, index) else {
                            return format!("{key}: null");
                        };
                        let raw = match kind(index) {
                            ColumnKind::Integer | ColumnKind::Decimal => is_number_with_exponent(&text),
                            ColumnKind::Json => serde_json::from_str::<serde_json::Value>(&text).is_ok(),
                            _ => false,
                        };
                        if raw {
                            format!("{key}: {text}")
                        } else {
                            format!("{key}: {}", json_string(&text))
                        }
                    })
                    .collect();
                objects.push(format!("  {{{}}}", pairs.join(", ")));
            }
            let body = if objects.is_empty() {
                "[]".to_owned()
            } else {
                format!("[{newline}{}{newline}]", objects.join(&format!(",{newline}")))
            };
            return body + newline;
        }
        ExportFormat::Sql => {
            let table: Vec<String> = options
                .table_name
                .split('.')
                .filter(|p| !p.is_empty())
                .map(|p| quote::identifier(p, engine))
                .collect();
            let table = if table.is_empty() {
                quote::identifier("export", engine)
            } else {
                table.join(".")
            };
            let header = format!(
                "INSERT INTO {table} ({}) VALUES",
                names
                    .iter()
                    .map(|n| quote::identifier(n, engine))
                    .collect::<Vec<_>>()
                    .join(", ")
            );
            let literal = |text: Option<String>, index: usize| -> String {
                let Some(text) = text else { return "NULL".to_owned() };
                if matches!(kind(index), ColumnKind::Integer | ColumnKind::Decimal) && is_number_with_exponent(&text) {
                    return text;
                }
                if kind(index) == ColumnKind::Binary
                    && let Some(hex) = binary::literal(&text)
                {
                    return hex;
                }
                let escaped = if engine == DatabaseEngine::Mysql {
                    text.replace('\\', "\\\\").replace('\'', "''")
                } else {
                    text.replace('\'', "''")
                };
                format!("'{escaped}'")
            };
            let size = usize::try_from(options.rows_per_insert.max(1)).unwrap_or(1);
            for chunk in result.rows.chunks(size) {
                let values: Vec<String> = chunk
                    .iter()
                    .map(|row| {
                        let list: Vec<String> = columns.iter().map(|&i| literal(value(row, i), i)).collect();
                        format!("  ({})", list.join(", "))
                    })
                    .collect();
                lines.push(format!("{header}{newline}{};", values.join(&format!(",{newline}"))));
            }
        }
        ExportFormat::Markdown => {
            let cell = |text: &str| text.replace('|', "\\|").replace('\r', "").replace('\n', "<br>");
            lines.push(format!(
                "| {} |",
                names.iter().map(|n| cell(n)).collect::<Vec<_>>().join(" | ")
            ));
            lines.push(format!(
                "|{}",
                columns
                    .iter()
                    .map(|&i| if matches!(kind(i), ColumnKind::Integer | ColumnKind::Decimal) {
                        " ---: |"
                    } else {
                        " --- |"
                    })
                    .collect::<String>()
            ));
            for row in &result.rows {
                let cells: Vec<String> = columns
                    .iter()
                    .map(|&i| value(row, i).map_or_else(|| options.null_text.clone(), |v| cell(&v)))
                    .collect();
                lines.push(format!("| {} |", cells.join(" | ")));
            }
        }
    }
    let mut text = lines.join(newline);
    if !lines.is_empty() {
        text.push_str(newline);
    }
    text
}

/// A query result sorted locally in the Data tab (header click – the engine keeps the server's order): `order` =
/// the shown rows as indexes into `result.rows`, in display order. `None` = not a permutation of all rows (a stale
/// or forged request – refused instead of exporting other rows than the ones shown).
pub fn reordered(result: &TabularResult, order: &[usize]) -> Option<TabularResult> {
    if order.len() != result.rows.len() {
        return None;
    }
    let mut seen = vec![false; order.len()];
    let mut rows = Vec::with_capacity(order.len());
    for &index in order {
        if std::mem::replace(seen.get_mut(index)?, true) {
            return None;
        }
        rows.push(result.rows.get(index)?.clone());
    }
    Some(TabularResult::new(result.columns.clone(), rows))
}

/// Sorts all rows (export of "All rows" while the shown result is sorted locally) by one column the way the Data grid
/// does: NULL first, two numbers by value, other text case-insensitively with digit runs compared as numbers. Stable.
/// The grid uses the browser's collator – accents may order slightly differently.
pub fn sort_rows(result: &mut TabularResult, column: usize, descending: bool) {
    result.rows.sort_by(|a, b| {
        let x = a.get(column).cloned().flatten();
        let y = b.get(column).cloned().flatten();
        let order = compare_cells(x.as_deref(), y.as_deref());
        if descending { order.reverse() } else { order }
    });
}

/// Cell order of [`sort_rows`].
pub fn compare_cells(x: Option<&str>, y: Option<&str>) -> std::cmp::Ordering {
    use std::cmp::Ordering;
    let (Some(x), Some(y)) = (x, y) else {
        return match (x, y) {
            (None, None) => Ordering::Equal,
            (None, Some(_)) => Ordering::Less,
            _ => Ordering::Greater,
        };
    };
    let number = |v: &str| v.trim().parse::<f64>().ok().filter(|n| n.is_finite());
    if let (Some(nx), Some(ny)) = (number(x), number(y)) {
        return nx.partial_cmp(&ny).unwrap_or(Ordering::Equal);
    }
    natural(&x.to_lowercase(), &y.to_lowercase())
}

/// Text order with digit runs compared by value ("a2" < "a10").
fn natural(x: &str, y: &str) -> std::cmp::Ordering {
    use std::cmp::Ordering;
    let (mut a, mut b) = (x.chars().peekable(), y.chars().peekable());
    loop {
        match (a.peek().copied(), b.peek().copied()) {
            (None, None) => return Ordering::Equal,
            (None, Some(_)) => return Ordering::Less,
            (Some(_), None) => return Ordering::Greater,
            (Some(ca), Some(cb)) if ca.is_ascii_digit() && cb.is_ascii_digit() => {
                let run = |it: &mut std::iter::Peekable<std::str::Chars<'_>>| {
                    let mut digits = String::new();
                    while let Some(c) = it.peek().copied().filter(char::is_ascii_digit) {
                        digits.push(c);
                        it.next();
                    }
                    digits
                };
                let (da, db) = (run(&mut a), run(&mut b));
                let (ta, tb) = (da.trim_start_matches('0'), db.trim_start_matches('0'));
                let order = ta.len().cmp(&tb.len()).then_with(|| ta.cmp(tb));
                if order != Ordering::Equal {
                    return order;
                }
            }
            (Some(ca), Some(cb)) => {
                if ca != cb {
                    return ca.cmp(&cb);
                }
                a.next();
                b.next();
            }
        }
    }
}

/// File contents (BOM for CSV when asked).
pub fn data(text: &str, options: &ExportOptions) -> Vec<u8> {
    let mut data = Vec::with_capacity(text.len() + 3);
    if options.bom && options.format == ExportFormat::Csv {
        data.extend_from_slice(&[0xEF, 0xBB, 0xBF]);
    }
    data.extend_from_slice(text.as_bytes());
    data
}

/// JSON string literal (control characters as `\u00xx`, everything else verbatim).
pub fn json_string(text: &str) -> String {
    let mut out = String::from("\"");
    for c in text.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if u32::from(c) < 0x20 => {
                let _ = write!(out, "\\u{:04x}", u32::from(c));
            }
            c => out.push(c),
        }
    }
    out.push('"');
    out
}
