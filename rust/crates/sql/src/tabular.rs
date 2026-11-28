//! Result of `mysql --batch` / `psql -A` output (`TabularResult`). Server output is
//! untrusted text – the parsers never fail, odd input gives short rows.

use crate::text::{localized_standard_compare, parse_double, stable_sort};

/// psql structured mode (Data tab): fields separated by U+001F; values may contain tabs and line breaks (they split
/// rows in the plain output), never a NUL.
pub const POSTGRES_FIELD_SEPARATOR: &str = "\u{1F}";
/// psql structured mode: NULL is U+001E (distinct from the text 'NULL').
pub const POSTGRES_NULL_MARKER: &str = "\u{1E}";

/// Header line + rows; NULL → `None`.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct TabularResult {
    pub columns: Vec<String>,
    pub rows: Vec<Vec<Option<String>>>,
}

impl TabularResult {
    pub fn new(columns: Vec<String>, rows: Vec<Vec<Option<String>>>) -> Self {
        Self { columns, rows }
    }

    /// `escaped`: MySQL batch output (`\t`, `\n`, `\\`, `\0` escaped). psql prints values as they are – a value with a
    /// line break splits the row there (shown as a short row).
    pub fn parse(text: &str, escaped: bool) -> Self {
        if text == "(no rows)" {
            return Self::default();
        }
        let mut lines: Vec<&str> = text.split('\n').collect();
        if lines.last() == Some(&"") {
            lines.pop();
        }
        let Some(header) = lines.first() else {
            return Self::default();
        };
        let field = |f: &str| if escaped { unescape(f) } else { f.to_owned() };
        let columns = header.split('\t').map(field).collect();
        let rows = lines[1..]
            .iter()
            .map(|line| {
                line.split('\t')
                    .map(|f| if f == "NULL" { None } else { Some(field(f)) })
                    .collect()
            })
            .collect();
        Self { columns, rows }
    }

    /// `PostgresClient.run(structured: true)` output: records end with NUL (the last one may end with a line break
    /// instead), fields separated by U+001F, NULL = U+001E. Values keep line breaks and tabs.
    pub fn parse_postgres(text: &str) -> Self {
        let mut records: Vec<String> = text.split('\0').map(str::to_owned).collect();
        if records.last().is_some_and(String::is_empty) {
            records.pop();
        }
        if let Some(last) = records.last_mut() {
            // only a bare trailing "\n" is dropped – a trailing "\r\n" stays
            if last.ends_with('\n') && !last.ends_with("\r\n") {
                last.pop();
            }
        }
        if records.last().is_some_and(String::is_empty) {
            records.pop();
        }
        let Some(header) = records.first() else {
            return Self::default();
        };
        let columns = header.split(POSTGRES_FIELD_SEPARATOR).map(str::to_owned).collect();
        let rows = records[1..]
            .iter()
            .map(|record| {
                record
                    .split(POSTGRES_FIELD_SEPARATOR)
                    .map(|v| {
                        if v == POSTGRES_NULL_MARKER {
                            None
                        } else {
                            Some(v.to_owned())
                        }
                    })
                    .collect()
            })
            .collect();
        Self { columns, rows }
    }

    /// Rows over `limit` dropped (a query run with `maxRows: limit + 1`); `true` = there were more.
    pub fn limited(&self, limit: usize) -> (Self, bool) {
        if self.rows.len() <= limit {
            return (self.clone(), false);
        }
        (
            Self {
                columns: self.columns.clone(),
                rows: self.rows[..limit].to_vec(),
            },
            true,
        )
    }

    /// Output of a free query run with `maxRows: limit + 1`: drops the client's limit note and rows over the limit.
    pub fn parse_limited(text: &str, escaped: bool, limit: usize) -> (Self, bool) {
        let mut lines: Vec<&str> = text.split('\n').collect();
        while let Some(last) = lines.last() {
            if last.starts_with("(row limit ") || last.starts_with("… output truncated") || last.is_empty() {
                lines.pop();
            } else {
                break;
            }
        }
        let mut result = Self::parse(&lines.join("\n"), escaped);
        let more = result.rows.len() > limit;
        if more {
            result.rows.truncate(limit);
        }
        (result, more)
    }

    /// `DatabaseConnection.runTable` for MySQL: drops the client's "(row limit …" note and empty trailing lines, then
    /// parses the batch output (escaped).
    pub fn parse_mysql_table(text: &str) -> Self {
        let mut lines: Vec<&str> = text.split('\n').collect();
        while let Some(last) = lines.last() {
            if last.starts_with("(row limit ") || last.is_empty() {
                lines.pop();
            } else {
                break;
            }
        }
        Self::parse(&lines.join("\n"), true)
    }

    /// Local sort for query results (numbers numerically, NULL first).
    #[must_use]
    pub fn sorted(&self, column: usize, descending: bool) -> Self {
        let mut rows = self.rows.clone();
        let less = |a: &Vec<Option<String>>, b: &Vec<Option<String>>| -> bool {
            let x = a.get(column).cloned().flatten();
            let y = b.get(column).cloned().flatten();
            let ascending = match (x, y) {
                (None, None) => return false,
                (None, Some(_)) => true,
                (Some(_), None) => false,
                (Some(x), Some(y)) => {
                    if let (Some(dx), Some(dy)) = (parse_double(&x), parse_double(&y)) {
                        // `dx == dy` (equal → keep order; NaN is never equal)
                        if dx.partial_cmp(&dy) == Some(std::cmp::Ordering::Equal) {
                            return false;
                        }
                        dx < dy
                    } else {
                        match localized_standard_compare(&x, &y) {
                            std::cmp::Ordering::Equal => return false,
                            order => order == std::cmp::Ordering::Less,
                        }
                    }
                }
            };
            if descending { !ascending } else { ascending }
        };
        stable_sort(&mut rows, &less);
        Self {
            columns: self.columns.clone(),
            rows,
        }
    }
}

/// MySQL batch escapes: `\t`, `\n`, `\0`, any other escaped character as itself.
pub fn unescape(value: &str) -> String {
    if !value.contains('\\') {
        return value.to_owned();
    }
    let mut result = String::with_capacity(value.len());
    let mut escaping = false;
    for ch in value.chars() {
        if escaping {
            match ch {
                't' => result.push('\t'),
                'n' => result.push('\n'),
                '0' => result.push('\0'),
                _ => result.push(ch),
            }
            escaping = false;
        } else if ch == '\\' {
            escaping = true;
        } else {
            result.push(ch);
        }
    }
    result
}
