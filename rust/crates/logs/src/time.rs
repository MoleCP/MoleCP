//! Times of log lines: a value in a known layout (`molecp_core::log_format::TimeLayout`) → Unix milliseconds (UTC).
//! The same token walk exists once more as a jq function (`jq::PROGRAM`) so the server can filter by time without
//! `strptime` (its `%z` support differs between C libraries); tests compare both on the same values.
//!
//! Times without a zone are taken as UTC (MySQL writes UTC by default; the answer says so).

use molecp_core::log_format::{TimeLayout, TimeToken};
use serde_json::Value;

const MONTHS: [&str; 12] = [
    "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
];

/// Layouts tried on values of an unknown time field (JSON / logfmt / csv / text), most specific first.
pub const AUTO_LAYOUTS: [&str; 9] = [
    "%Y-%m-%dT%H:%M:%S%f%z",
    "%Y-%m-%d %H:%M:%S%f%z",
    "%Y-%m-%d %H:%M:%S%f UTC",
    "%Y%m%d %H:%M:%S",
    "%Y/%m/%d %H:%M:%S%f%z",
    "%d/%b/%Y:%H:%M:%S %z",
    "%b %e %H:%M:%S %Y",
    "%Y-%m-%dT%H:%M%z",
    "%s",
];

/// Field names a time is looked for in when the module names none (first that holds a time wins).
pub const TIME_FIELDS: [&str; 11] = [
    "time",
    "timestamp",
    "@timestamp",
    "ts",
    "date",
    "datetime",
    "logged",
    "event_time",
    "start_time",
    "t",
    "@t",
];

/// Days since 1970-01-01 of a civil date (proleptic Gregorian) – Howard Hinnant's algorithm.
pub fn days_from_civil(year: i64, month: i64, day: i64) -> i64 {
    let y = if month <= 2 { year - 1 } else { year };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let mp = (month + 9) % 12;
    let doy = (153 * mp + 2) / 5 + day - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

/// The civil date of a day number (inverse of [`days_from_civil`]).
pub fn civil_from_days(days: i64) -> (i64, i64, i64) {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    (
        if month <= 2 {
            yoe + era * 400 + 1
        } else {
            yoe + era * 400
        },
        month,
        day,
    )
}

/// Unix time in any unit (seconds, ms, µs – by size) → milliseconds.
pub fn epoch_ms(n: f64) -> Option<i64> {
    if !n.is_finite() || n < 0.0 {
        return None;
    }
    let ms = if n > 1e15 {
        n / 1000.0
    } else if n > 1e12 {
        n
    } else {
        n * 1000.0
    };
    // f64 → i64 of a finite, non-negative value below 2^63
    #[allow(clippy::cast_possible_truncation)]
    Some(ms.round() as i64)
}

fn digits(s: &[u8], at: usize, n: usize) -> Option<i64> {
    let part = s.get(at..at + n)?;
    if !part.iter().all(u8::is_ascii_digit) {
        return None;
    }
    std::str::from_utf8(part).ok()?.parse().ok()
}

/// Parses `text` from its start in `layout`; returns the time and the bytes consumed.
pub fn parse_prefix(text: &str, layout: &TimeLayout) -> Option<(i64, usize)> {
    let s = text.as_bytes();
    let (mut year, mut month, mut day, mut hour, mut minute, mut second) = (1970, 1, 1, 0, 0, 0);
    let (mut millis, mut offset_minutes) = (0i64, 0i64);
    let mut i = 0usize;
    for token in layout.tokens() {
        match *token {
            TimeToken::Year => {
                year = digits(s, i, 4)?;
                i += 4;
            }
            TimeToken::Month => {
                month = digits(s, i, 2)?;
                i += 2;
            }
            TimeToken::MonthName => {
                let name = text.get(i..i + 3)?;
                month = i64::try_from(MONTHS.iter().position(|m| m.eq_ignore_ascii_case(name))? + 1).ok()?;
                i += 3;
            }
            TimeToken::Day => {
                day = digits(s, i, 2)?;
                i += 2;
            }
            TimeToken::DaySpace => {
                day = if s.get(i) == Some(&b' ') {
                    digits(s, i + 1, 1)?
                } else {
                    digits(s, i, 2)?
                };
                i += 2;
            }
            TimeToken::Hour => {
                hour = digits(s, i, 2)?;
                i += 2;
            }
            TimeToken::Minute => {
                minute = digits(s, i, 2)?;
                i += 2;
            }
            TimeToken::Second => {
                second = digits(s, i, 2)?;
                i += 2;
            }
            TimeToken::Fraction => {
                if matches!(s.get(i), Some(b'.' | b',')) {
                    let n = s[i + 1..].iter().take(9).take_while(|b| b.is_ascii_digit()).count();
                    if n > 0 {
                        let mut frac = digits(s, i + 1, n)?;
                        for _ in n..3 {
                            frac *= 10;
                        }
                        for _ in 3..n {
                            frac /= 10;
                        }
                        millis = frac;
                        i += 1 + n;
                    }
                }
            }
            TimeToken::Zone => match s.get(i) {
                Some(b'Z' | b'z') => i += 1,
                Some(sign @ (b'+' | b'-')) => {
                    let hh = digits(s, i + 1, 2)?;
                    let (mm, used) = if s.get(i + 3) == Some(&b':') {
                        (digits(s, i + 4, 2)?, 6)
                    } else if let Some(mm) = digits(s, i + 3, 2) {
                        (mm, 5)
                    } else {
                        (0, 3)
                    };
                    offset_minutes = (hh * 60 + mm) * if *sign == b'-' { -1 } else { 1 };
                    i += used;
                }
                _ => {}
            },
            TimeToken::Epoch => {
                let n = s[i..].iter().take_while(|b| b.is_ascii_digit() || **b == b'.').count();
                let value: f64 = text.get(i..i + n)?.parse().ok()?;
                return Some((epoch_ms(value)?, i + n));
            }
            TimeToken::Lit(c) => {
                let mut buf = [0u8; 4];
                let lit = c.encode_utf8(&mut buf).as_bytes();
                if s.get(i..i + lit.len())? != lit {
                    return None;
                }
                i += lit.len();
            }
        }
    }
    if !(1..=12).contains(&month) || !(1..=31).contains(&day) || hour > 23 || minute > 59 || second > 60 {
        return None;
    }
    let seconds = days_from_civil(year, month, day) * 86_400 + hour * 3600 + minute * 60 + second - offset_minutes * 60;
    Some((seconds * 1000 + millis, i))
}

/// The whole of `text` in `layout` (trailing text refused).
pub fn parse(text: &str, layout: &TimeLayout) -> Option<i64> {
    parse_prefix(text, layout)
        .filter(|(_, used)| *used == text.len())
        .map(|(t, _)| t)
}

/// The first auto layout that reads the whole value.
pub fn detect_layout(text: &str) -> Option<TimeLayout> {
    AUTO_LAYOUTS
        .iter()
        .filter_map(|l| TimeLayout::parse(l).ok())
        .find(|l| parse(text.trim(), l).is_some())
}

/// A time from a record value: numbers are Unix time, strings in `layout` (detected when `None`).
pub fn of_value(value: &Value, layout: Option<&TimeLayout>) -> Option<i64> {
    match value {
        Value::Number(n) => n.as_f64().and_then(epoch_ms),
        Value::String(s) => match layout {
            Some(l) => parse(s.trim(), l),
            None => detect_layout(s).and_then(|l| parse(s.trim(), &l)),
        },
        _ => None,
    }
}

/// `2026-12-12T21:14:05Z` (milliseconds only when set).
pub fn format(ms: i64) -> String {
    let secs = ms.div_euclid(1000);
    let millis = ms.rem_euclid(1000);
    let (y, m, d) = civil_from_days(secs.div_euclid(86_400));
    let rest = secs.rem_euclid(86_400);
    let base = format!(
        "{y:04}-{m:02}-{d:02}T{:02}:{:02}:{:02}",
        rest / 3600,
        rest % 3600 / 60,
        rest % 60
    );
    if millis == 0 {
        format!("{base}Z")
    } else {
        format!("{base}.{millis:03}Z")
    }
}

/// A time given by an assistant or the UI: RFC 3339 / `YYYY-MM-DD[ HH:MM[:SS]]` (UTC unless a zone is given), Unix
/// time, or relative to `now_ms` (`15m`, `24h`, `7d`, `now`).
pub fn parse_user(text: &str, now_ms: i64) -> Option<i64> {
    let t = text.trim();
    if t.eq_ignore_ascii_case("now") {
        return Some(now_ms);
    }
    if let Some(unit) = t.chars().last().filter(|c| "smhdw".contains(*c))
        && let Ok(n) = t[..t.len() - 1].trim().parse::<i64>()
        && n >= 0
    {
        let factor = match unit {
            's' => 1_000,
            'm' => 60_000,
            'h' => 3_600_000,
            'd' => 86_400_000,
            _ => 7 * 86_400_000,
        };
        return now_ms.checked_sub(n.checked_mul(factor)?);
    }
    if let Some(ms) = detect_layout(t).and_then(|l| parse(t, &l)) {
        return Some(ms);
    }
    for layout in ["%Y-%m-%d %H:%M", "%Y-%m-%dT%H:%M"] {
        if let Ok(l) = TimeLayout::parse(layout)
            && let Some(ms) = parse(t, &l)
        {
            return Some(ms);
        }
    }
    let date = TimeLayout::parse("%Y-%m-%d %H:%M").ok()?;
    parse(&format!("{t} 00:00"), &date)
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    fn l(s: &str) -> TimeLayout {
        TimeLayout::parse(s).unwrap()
    }

    #[test]
    fn layouts() {
        let combined = l("%d/%b/%Y:%H:%M:%S %z");
        assert_eq!(
            parse("12/Dec/2026:21:14:05 +0100", &combined).map(format).unwrap(),
            "2026-12-12T20:14:05Z"
        );
        let iso = l("%Y-%m-%dT%H:%M:%S%f%z");
        assert_eq!(
            parse("2026-12-12T20:14:05.250Z", &iso).map(format).unwrap(),
            "2026-12-12T20:14:05.250Z"
        );
        assert_eq!(
            parse("2026-12-12T21:14:05+01:00", &iso).map(format).unwrap(),
            "2026-12-12T20:14:05Z"
        );
        assert_eq!(
            parse("2026-12-12T20:14:05", &iso).map(format).unwrap(),
            "2026-12-12T20:14:05Z"
        );
        assert!(parse("2026-13-12T20:14:05", &iso).is_none());
        assert!(parse("2026-12-12T20:14:05 tail", &iso).is_none());
        assert_eq!(
            parse_prefix("2026/12/12 20:14:05 [error] 1#1", &l("%Y/%m/%d %H:%M:%S"))
                .unwrap()
                .1,
            19
        );
        let syslog = l("%b %e %H:%M:%S %Y");
        assert_eq!(
            parse("Dec  2 08:00:00 2026", &syslog).map(format).unwrap(),
            "2026-12-02T08:00:00Z"
        );
        assert_eq!(epoch_ms(1_765_570_445.0), Some(1_765_570_445_000));
        assert_eq!(epoch_ms(1_765_570_445_123.0), Some(1_765_570_445_123));
        assert_eq!(
            detect_layout("2026-12-12 20:14:05.123456").unwrap().as_str(),
            "%Y-%m-%d %H:%M:%S%f%z"
        );
        for days in [-1000, 0, 19_000, 20_434] {
            let (y, m, d) = civil_from_days(days);
            assert_eq!(days_from_civil(y, m, d), days);
        }
    }

    #[test]
    fn user_times() {
        let now = parse("2026-12-12T12:00:00Z", &l("%Y-%m-%dT%H:%M:%S%f%z")).unwrap();
        assert_eq!(parse_user("24h", now).map(format).unwrap(), "2026-12-11T12:00:00Z");
        assert_eq!(
            parse_user("2026-12-01", now).map(format).unwrap(),
            "2026-12-01T00:00:00Z"
        );
        assert_eq!(
            parse_user("2026-12-01 08:30", now).map(format).unwrap(),
            "2026-12-01T08:30:00Z"
        );
        assert!(parse_user("yesterday", now).is_none());
    }
}
