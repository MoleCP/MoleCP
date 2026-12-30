//! Time formatting without a date crate (the app only needs local timestamps for logs and generated files).

use std::time::{SystemTime, UNIX_EPOCH};

use crate::ffi;

pub fn unix_now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| i64::try_from(d.as_secs()).unwrap_or(i64::MAX))
}

/// `YYYY-MM-DD HH:MM:SS` in local time (the format of the generated config's marker line).
pub fn local_timestamp(secs: i64) -> String {
    match ffi::local_time(secs) {
        Some((y, mo, d, h, mi, s)) => format!("{y:04}-{mo:02}-{d:02} {h:02}:{mi:02}:{s:02}"),
        None => String::from("1970-01-01 00:00:00"),
    }
}

/// `YYYY-MM-DD` in local time – the day of a day file (MCP activity log, ADR 0040).
pub fn local_date(secs: i64) -> String {
    local_timestamp(secs).chars().take(10).collect()
}

/// The local hour (0–23) – the overview of a day in the Activity page.
pub fn local_hour(secs: i64) -> usize {
    ffi::local_time(secs).map_or(0, |t| t.3.try_into().unwrap_or(0))
}

/// Unix time in milliseconds.
pub fn unix_millis() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| i64::try_from(d.as_millis()).unwrap_or(i64::MAX))
}
