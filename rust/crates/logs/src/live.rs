//! Live view of a log in the Data tab (ADR 0062 addendum 2026-12-12): the app asks the server every few seconds for
//! what was appended to the current file since the last time ([`step`] decides where to read – rotation, falling
//! behind), [`LiveFeed`] turns those bytes into whole lines and matching rows with a sequence number, kept in a ring
//! buffer the window reads from ("rows after n"). Polling instead of a `tail -f` that runs for hours: every request is
//! one short, fixed command over the session master, a hidden or closed window simply stops asking, and the SFTP-only
//! mode works the same way (`read_from` an offset).

use std::collections::VecDeque;

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::parse::{LineParser, Parsed};
use crate::query::Query;

/// Bytes kept of an unfinished last line; a longer line is cut there (counted in `cut`).
pub const MAX_LINE: usize = 256 * 1024;
/// Characters of one value in a live row (the grid shows the start; the whole line stays on the server).
const VALUE_CHARS: usize = 4000;

/// Where the reader stands in the current file.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Position {
    /// Next byte to read; `None` before the first answer.
    pub offset: Option<u64>,
    /// What identifies the file (inode on a shell server; `None` over SFTP – the size alone decides there).
    pub file: Option<String>,
}

/// Where the next read starts.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Step {
    pub start: u64,
    /// Bytes left out because more was written than one read may take (`max`).
    pub skipped: u64,
    /// The file was replaced (other inode) or truncated: read the new one from its start.
    pub rotated: bool,
    /// The read starts inside a line: drop everything up to the first line break.
    pub cut_first: bool,
}

/// The next read for a file of `size` bytes (identified by `file`): at most `max` bytes, the newest part when more
/// was written; the first read starts `back` bytes before the end.
pub fn step(pos: &Position, size: u64, file: Option<&str>, max: u64, back: u64) -> Step {
    let (start, rotated) = match pos.offset {
        None => (size.saturating_sub(back), false),
        Some(offset) => {
            let replaced = pos.file.is_some() && file.is_some() && pos.file.as_deref() != file;
            if replaced || size < offset {
                (0, true)
            } else {
                (offset, false)
            }
        }
    };
    let pending = size.saturating_sub(start);
    let skipped = pending.saturating_sub(max);
    let start = start + skipped;
    Step {
        start,
        skipped,
        rotated,
        cut_first: start > 0 && (pos.offset.is_none() || skipped > 0),
    }
}

/// One shown line: sequence number (counts every matching line since the start), time, fields.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LiveRow {
    pub seq: u64,
    pub t: Option<i64>,
    pub r: Map<String, Value>,
}

/// Lines → matching rows in a ring buffer.
#[derive(Debug, Clone)]
pub struct LiveFeed {
    parser: LineParser,
    query: Query,
    carry: Vec<u8>,
    rows: VecDeque<LiveRow>,
    cap: usize,
    next: u64,
    /// Lines read, matching lines, lines the format could not read, lines cut at [`MAX_LINE`].
    pub lines: u64,
    pub matched: u64,
    pub unparsed: u64,
    pub cut: u64,
}

fn capped(v: &Value) -> Value {
    match v {
        Value::String(s) if s.chars().count() > VALUE_CHARS => {
            Value::String(s.chars().take(VALUE_CHARS).collect::<String>() + "…")
        }
        other => other.clone(),
    }
}

impl LiveFeed {
    /// `query` without a time window (a live view has none); `cap` = rows kept.
    pub fn new(parser: LineParser, mut query: Query, cap: usize) -> Self {
        query.from = None;
        query.to = None;
        Self {
            parser,
            query,
            carry: Vec::new(),
            rows: VecDeque::new(),
            cap: cap.max(1),
            next: 1,
            lines: 0,
            matched: 0,
            unparsed: 0,
            cut: 0,
        }
    }

    /// The file was replaced: an unfinished line of the old one is dropped.
    pub fn reset(&mut self) {
        self.carry.clear();
    }

    /// New bytes of the file; `cut_first` = they start inside a line (dropped up to the first line break).
    pub fn feed(&mut self, bytes: &[u8], cut_first: bool) {
        let mut bytes = bytes;
        if cut_first {
            self.carry.clear();
            match bytes.iter().position(|b| *b == b'\n') {
                Some(i) => bytes = &bytes[i + 1..],
                None => return,
            }
        }
        for part in bytes.split_inclusive(|b| *b == b'\n') {
            if part.last() == Some(&b'\n') {
                let mut line = std::mem::take(&mut self.carry);
                line.extend_from_slice(&part[..part.len() - 1]);
                self.line(&line);
            } else if self.carry.len() < MAX_LINE {
                let room = MAX_LINE - self.carry.len();
                self.carry.extend_from_slice(&part[..part.len().min(room)]);
                if part.len() > room {
                    self.cut += 1;
                }
            }
        }
    }

    fn line(&mut self, raw: &[u8]) {
        let text = String::from_utf8_lossy(raw);
        let line = text.strip_suffix('\r').unwrap_or(&text);
        if line.is_empty() {
            return;
        }
        self.lines += 1;
        if !self.query.matches_line(line) {
            return;
        }
        let (t, r) = match self.parser.parse(line) {
            Parsed::Header => return,
            Parsed::Record(record) => {
                if !self.query.matches(&record) {
                    return;
                }
                (
                    record.time,
                    record.fields.iter().map(|(k, v)| (k.clone(), capped(v))).collect(),
                )
            }
            // a line the format cannot read (a stack trace, a message of another program) is shown as it is – but
            // only while no field condition decides
            Parsed::Unparsed => {
                self.unparsed += 1;
                if !self.query.conditions.is_empty() {
                    return;
                }
                let mut r = Map::new();
                r.insert("line".into(), capped(&Value::String(line.to_owned())));
                (None, r)
            }
        };
        self.matched += 1;
        self.rows.push_back(LiveRow { seq: self.next, t, r });
        self.next += 1;
        if self.rows.len() > self.cap {
            self.rows.pop_front();
        }
    }

    /// Rows with a sequence number above `after`, at most `max` (the oldest of them first), and whether rows after
    /// `after` already left the buffer.
    pub fn after(&self, after: u64, max: usize) -> (Vec<LiveRow>, bool) {
        let gap = self.rows.front().is_some_and(|r| r.seq > after + 1);
        let newer: Vec<&LiveRow> = self.rows.iter().filter(|r| r.seq > after).collect();
        let skip = newer.len().saturating_sub(max);
        (newer.into_iter().skip(skip).cloned().collect(), gap || skip > 0)
    }

    /// The newest sequence number handed out (0 = none yet).
    pub fn last(&self) -> u64 {
        self.next - 1
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;
    use crate::query::Condition;
    use molecp_core::log_format::{CsvDelimiter, LogFormat};
    use serde_json::json;

    fn feed(conditions: Vec<Condition>, text: Option<&str>) -> LiveFeed {
        let parser = LineParser::new(LogFormat::Json, None, &[], CsvDelimiter::Comma, None, None).unwrap();
        LiveFeed::new(parser, Query::new(conditions, Some(1), Some(2), text).unwrap(), 3)
    }

    #[test]
    fn positions() {
        let first = step(&Position::default(), 10_000, Some("7"), 4096, 1000);
        assert_eq!((first.start, first.skipped, first.cut_first), (9000, 0, true));
        let at = |offset| Position {
            offset: Some(offset),
            file: Some("7".into()),
        };
        assert_eq!(step(&at(9000), 9500, Some("7"), 4096, 1000).start, 9000);
        assert!(!step(&at(9000), 9500, Some("7"), 4096, 1000).cut_first);
        let behind = step(&at(1000), 100_000, Some("7"), 4096, 1000);
        assert_eq!((behind.start, behind.skipped, behind.cut_first), (95_904, 94_904, true));
        let rotated = step(&at(9000), 200, Some("8"), 4096, 1000);
        assert!(rotated.rotated && rotated.start == 0 && !rotated.cut_first);
        assert!(
            step(&at(9000), 200, None, 4096, 1000).rotated,
            "truncated (SFTP: size only)"
        );
        assert_eq!(step(&Position::default(), 300, None, 4096, 1000).start, 0);
    }

    #[test]
    fn lines_rows_and_buffer() {
        let mut f = feed(Vec::new(), None);
        // a cut first read drops the partial line; an unfinished last line waits for its end
        f.feed(b"tail of a line\n{\"a\":1}\n{\"a\":", true);
        assert_eq!(f.last(), 1);
        f.feed(b"2}\nnot json\n", false);
        assert_eq!(f.last(), 3, "the time window of the query is ignored live");
        assert_eq!(f.unparsed, 1);
        let (rows, gap) = f.after(0, 10);
        assert_eq!(rows.iter().map(|r| r.seq).collect::<Vec<_>>(), [1, 2, 3]);
        assert!(!gap);
        assert_eq!(rows[2].r.get("line"), Some(&json!("not json")));
        f.feed(b"{\"a\":3}\n{\"a\":4}\n", false);
        let (rows, gap) = f.after(0, 10);
        assert_eq!(rows.first().map(|r| r.seq), Some(3));
        assert!(gap, "rows 1 and 2 left the buffer");
        let (rows, gap) = f.after(3, 1);
        assert_eq!((rows.len(), rows[0].seq, gap), (1, 5, true));
        assert!(f.after(5, 10).0.is_empty());
    }

    #[test]
    fn conditions_text_and_long_lines() {
        let c = Condition::from_json(&json!({"field": "level", "value": "error"})).unwrap();
        let mut f = feed(vec![c], Some("disk"));
        f.feed(
            b"{\"level\":\"error\",\"m\":\"disk full\"}\n{\"level\":\"info\",\"m\":\"disk ok\"}\n",
            false,
        );
        f.feed(b"{\"level\":\"error\",\"m\":\"net\"}\nplain disk text\n", false);
        assert_eq!(
            (f.lines, f.matched),
            (4, 1),
            "an unparsed line is not shown under a field condition"
        );
        let mut f = feed(Vec::new(), None);
        f.feed(&vec![b'x'; MAX_LINE + 10], false);
        f.feed(b"\n", false);
        assert_eq!(f.cut, 1);
        assert_eq!(
            f.after(0, 1).0[0].r["line"].as_str().map(|s| s.chars().count()),
            Some(VALUE_CHARS + 1)
        );
    }
}
