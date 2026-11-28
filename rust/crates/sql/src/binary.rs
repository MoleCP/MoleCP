//! Binary columns as readable text: 16 bytes (`binary(16)` UUIDs) as
//! UUID `d9eadf25-6e1f-…`, others as `0x…` hex. Input: MySQL `HEX(col)` (upper-case hex) or PostgreSQL bytea output
//! (`\x…`).

use std::collections::BTreeSet;

use crate::tabular::TabularResult;
use crate::text::is_hex_digit;

pub fn display(raw: &str) -> String {
    let hex = raw.strip_prefix("\\x").unwrap_or(raw).to_lowercase();
    if !hex.chars().all(is_hex_digit) {
        return raw.to_owned();
    }
    let chars: Vec<char> = hex.chars().collect();
    if chars.len() != 32 {
        return format!("0x{hex}");
    }
    let part = |a: usize, b: usize| chars[a..b].iter().collect::<String>();
    [part(0, 8), part(8, 12), part(12, 16), part(16, 20), part(20, 32)].join("-")
}

/// `^[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}$`
fn is_uuid(s: &str) -> bool {
    let groups: Vec<&str> = s.split('-').collect();
    groups.len() == 5
        && groups
            .iter()
            .zip([8, 4, 4, 4, 12])
            .all(|(g, n)| g.len() == n && g.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f')))
}

/// SQL literal for a shown value (quick filter, SQL export): `0x…` – `None` if it is no binary display value.
pub fn literal(shown: &str) -> Option<String> {
    let lower = shown.to_lowercase();
    let hex = if let Some(rest) = lower.strip_prefix("0x") {
        rest.to_owned()
    } else if is_uuid(&lower) {
        lower.replace('-', "")
    } else {
        return None;
    };
    if !hex.chars().all(is_hex_digit) || hex.chars().count() % 2 != 0 {
        return None;
    }
    Some(if hex.is_empty() {
        "''".to_owned()
    } else {
        format!("0x{hex}")
    })
}

/// Replaces the values of `columns` in `result` with their display form.
pub fn format(result: &TabularResult, columns: &BTreeSet<String>) -> TabularResult {
    let indexes: Vec<usize> = (0..result.columns.len())
        .filter(|&i| columns.contains(&result.columns[i]))
        .collect();
    if indexes.is_empty() {
        return result.clone();
    }
    let mut copy = result.clone();
    for row in &mut copy.rows {
        for &index in &indexes {
            if let Some(Some(value)) = row.get_mut(index) {
                *value = display(value);
            }
        }
    }
    copy
}
